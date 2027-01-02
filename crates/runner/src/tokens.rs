//! Counting tokens, and what they cost of the budget.
use std::collections::BTreeMap;

use harness::log::{Count, Tokens};

/// What a token costs, compared with one of new input. Each model has its own values:
/// "Costs of the models" in `docs/next-steps.md`.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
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

/// The time after which the shorter cache forgets.
const FIVE_MINUTES: u64 = 5 * 60 * 1000;
const ONE_HOUR: u64 = 60 * 60 * 1000;

/// A guess for text and JSON. For thinking, nobody has measured whether the estimate is too
/// low: only summaries of it arrive, but all of it is paid.
const CHARACTERS_PER_TOKEN: u64 = 3;

/// Counts the tokens of one agent, over all processes that continue its session.
///
/// The partial messages have exact numbers for each answer that is complete. The last
/// message of a process also has helper requests, such as compaction. It can include
/// earlier processes of the session: Claude Code (since 2.1.277) adds what it saved when
/// the last one ended normally. Nothing in the message says whether it did, so the counter
/// compares it with the answers.
///
/// Claude Code reports the tokens for a summary only in the last message. Until then, an
/// estimate counts, which is meant to be too high: see [`Counter::shorten`]. If there is no last
/// message, or an impossible one, the estimate stays, also in the log.
#[derive(Clone, Debug, Default)]
pub struct Counter {
    /// Everything before the answers in `answers`.
    before: Count,
    /// By the ID of the answer, because an answer comes in several messages.
    answers: BTreeMap<String, Counted>,
    /// The ID of the last answer.
    last: String,
    /// The estimate for the summaries of this process.
    summaries: Tokens,
    /// A summary of this process did not say how long the conversation was.
    has_unknown_summary: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct Counted {
    /// The output is only what the API had counted when the answer began.
    tokens: Tokens,
    /// The highest exact number that arrived.
    output: Option<u64>,
    /// How much of an answer arrived that is not complete.
    characters: u64,
}

impl Counted {
    fn tokens(&self) -> Tokens {
        let estimate = self.characters.div_ceil(CHARACTERS_PER_TOKEN);
        let exact = self.exact();
        Tokens {
            output: exact.output.max(estimate),
            ..exact
        }
    }

    /// What the messages said, so it was surely used. The output can be more.
    fn exact(&self) -> Tokens {
        Tokens {
            output: self.output.unwrap_or(self.tokens.output),
            ..self.tokens
        }
    }
}

/// The tokens of a process according to its answers and to its last message.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Comparison {
    pub counted: Tokens,
    pub reported: Tokens,
    /// Otherwise, the last message has less than the answers. It never reduces the count.
    pub is_possible: bool,
}

/// A time without a request that was longer than the shorter cache lasts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wait {
    pub milliseconds: u64,
    /// The tokens written again that a cache of 1 hour would still have had.
    pub again: u64,
}

impl Counter {
    /// Continues with what the log says about this agent.
    pub fn new(before: Count) -> Self {
        Self {
            before,
            ..Self::default()
        }
    }

    /// An answer begins now, in milliseconds since 1970.
    pub fn begin(&mut self, id: &str, tokens: Tokens, now: u64) -> Option<Wait> {
        let Count {
            answered_at,
            cached,
            ..
        } = self.before;
        // Also if all its numbers are 0. Otherwise, its output would go to the last one.
        self.answers.entry(id.into()).or_default();
        self.last = id.into();
        self.add(id, tokens);
        self.before.answered_at = now;
        self.before.cached = tokens.cache_read + tokens.cache_write();
        let milliseconds = now.saturating_sub(answered_at);
        let is_long = answered_at > 0 && milliseconds > FIVE_MINUTES;
        is_long.then(|| Wait {
            milliseconds,
            again: match milliseconds < ONE_HOUR {
                true => cached.min(tokens.cache_write()),
                false => 0,
            },
        })
    }

    pub fn part(&mut self, characters: usize) {
        if let Some(answer) = self.answers.get_mut(&self.last) {
            answer.characters += characters as u64;
        }
    }

    /// All output of the last answer until now. This is better than an estimate.
    pub fn output(&mut self, output: u64) {
        if let Some(answer) = self.answers.get_mut(&self.last) {
            answer.output = answer.output.max(Some(output));
            answer.characters = 0;
        }
    }

    /// A later message about the same answer can only have higher numbers.
    pub fn add(&mut self, id: &str, tokens: Tokens) {
        // Claude Code writes some answers itself, such as errors.
        if tokens == Tokens::default() {
            return;
        }
        let answer = self.answers.entry(id.into()).or_default();
        answer.tokens = answer.tokens.zip(tokens, u64::max);
        self.last = id.into();
    }

    /// Claude Code replaced the conversation by a summary. It reads the whole conversation for
    /// that, which counts at the full price, although the cache may have most of it. All that is
    /// left counts as output, although some of it may be old messages.
    pub fn shorten(&mut self, before: Option<u64>, after: Option<u64>) {
        self.has_unknown_summary |= before.is_none() || after.is_none();
        self.summaries = self.summaries
            + Tokens {
                input: before.unwrap_or(0),
                output: after.unwrap_or(0),
                ..Tokens::default()
            };
    }

    /// How long the conversation was at the last answer, with this answer.
    pub fn conversation(&self) -> u64 {
        let last = self.answers.get(&self.last).copied().unwrap_or_default();
        let last = last.tokens();
        last.input + last.cache_read + last.cache_write() + last.output
    }

    pub fn count(&self) -> Count {
        Count {
            total: self.before.total + self.counted() + self.summaries,
            estimated: self.before.estimated + self.summaries,
            ..self.before
        }
    }

    /// Only the answers, with an estimate for the output of each one that is not complete.
    fn counted(&self) -> Tokens {
        self.answers.values().map(Counted::tokens).sum()
    }

    /// Why the count is not exact. Empty if it is.
    pub fn doubts(&self) -> Vec<&'static str> {
        let mut answers = self.answers.values();
        let broke_off = answers.any(|answer| answer.output.is_none() || answer.characters > 0);
        [
            (
                broke_off,
                "an answer broke off before its exact output arrived",
            ),
            (
                self.count().estimated != Tokens::default(),
                "the tokens for a summary of the conversation are only an estimate",
            ),
            (
                self.has_unknown_summary,
                "Claude Code did not say how long the conversation was before or after a summary",
            ),
        ]
        .into_iter()
        .filter_map(|(is_so, why)| is_so.then_some(why))
        .collect()
    }

    /// Without estimates.
    fn exact(&self) -> Tokens {
        self.answers.values().map(Counted::exact).sum()
    }

    /// The same as [`Counter::correct`] for a last message without helper requests. It says
    /// nothing about summaries, so their estimates stay.
    pub fn correct_answers(&mut self, reported: Tokens) -> Comparison {
        let count = self.count();
        let has_unknown_summary = self.has_unknown_summary;
        self.before.total = self.before.without_estimates();
        (self.before.estimated, self.summaries) = Default::default();
        let comparison = self.correct(reported);
        self.before.estimated = count.estimated;
        self.before.total = self.before.total + count.estimated;
        self.has_unknown_summary = has_unknown_summary;
        comparison
    }

    /// Corrects the count with the last message of a process, which can replace estimates.
    /// Numbers that cannot be right never reduce the count.
    ///
    /// The message includes at least the input of all answers of this process. So what was
    /// saved from earlier processes is the largest possible number that leaves room for it.
    /// Estimates for summaries do not take part in this: they count what the cache had as new
    /// input, so they say nothing about the single numbers of the message.
    pub fn correct(&mut self, reported: Tokens) -> Comparison {
        let (counted, exact) = (self.counted(), self.exact());
        let all_before = self.before.without_estimates();
        let earlier = [all_before, self.before.reported, Tokens::default()];
        let found = earlier.into_iter().find_map(|earlier| {
            let known = earlier + counted;
            let new = with_times(reported, known).zip(earlier, u64::saturating_sub);
            includes(reported, known).then_some((earlier, new))
        });
        let new = found.map(|(_, new)| new);
        let is_possible = new.is_some_and(|new| new.output >= exact.output);
        // What counts for this process, if its answers and estimates have so many tokens.
        let corrected = |known: Tokens| match new {
            Some(new) if is_possible => new,
            // At least the input fits, and can have helper requests.
            Some(new) => new.zip(known, u64::max),
            None => known,
        };
        let without_estimates = corrected(counted);
        let with_estimates = corrected(counted + self.summaries);
        // The message can also have the exact numbers of an earlier process that did not say them
        // itself. It surely has them only if it has answers that no message before it had.
        let has_all_before = is_possible
            && all_before != self.before.reported
            && found.is_some_and(|(earlier, _)| earlier == all_before);
        if has_all_before {
            self.before.estimated = Tokens::default();
        }
        self.before.estimated =
            self.before.estimated + with_estimates.zip(without_estimates, u64::saturating_sub);
        self.before.total = all_before + without_estimates + self.before.estimated;
        if new.is_some() {
            self.before.reported = reported;
        }
        self.answers.clear();
        self.summaries = Tokens::default();
        self.has_unknown_summary &= !is_possible;
        Comparison {
            counted,
            reported: new.unwrap_or(reported),
            is_possible,
        }
    }
}

/// The last message does not always say how long the cache keeps what was written, but
/// the answers do. What is still not known counts as an hour.
fn with_times(all: Tokens, known: Tokens) -> Tokens {
    let missing = known.cache_write_5_minutes;
    let missing = missing.saturating_sub(all.cache_write_5_minutes);
    let missing = missing.min(all.cache_write_1_hour);
    Tokens {
        cache_write_5_minutes: all.cache_write_5_minutes + missing,
        cache_write_1_hour: all.cache_write_1_hour - missing,
        ..all
    }
}

/// Compares only the input. The output of an answer that broke off is a guess, also in
/// earlier processes.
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
        assert_eq!(counter.begin("a", tokens(1, 1, 100, 10), 1), None);
        counter.add("a", tokens(1, 1, 100, 10));
        counter.output(30);
        counter.add("a", tokens(1, 1, 100, 10));
        counter.output(40);
        counter.begin("b", tokens(2, 1, 110, 10), 2);
        assert_eq!(counter.count().total, tokens(3, 41, 210, 20));
        assert_eq!(counter.conversation(), 2 + 1 + 110 + 10);
        // Claude Code wrote this itself, so it is not the last answer.
        counter.add("error", Tokens::default());
        assert_eq!(counter.conversation(), 2 + 1 + 110 + 10);
        // With a helper request.
        let comparison = counter.correct(tokens(5, 500, 210, 20));
        assert_eq!(comparison.counted, tokens(3, 41, 210, 20));
        assert!(comparison.is_possible);
        assert_eq!(counter.count().total, tokens(5, 500, 210, 20));
    }

    #[test]
    fn an_answer_that_breaks_off_counts_as_an_estimate() {
        let mut counter = Counter::default();
        counter.part(100);
        counter.begin("a", tokens(1, 2, 0, 0), 1);
        counter.part(3);
        assert_eq!(counter.count().total.output, 2);
        counter.part(7);
        assert_eq!(counter.count().total.output, 4);
        // The exact number can also be lower.
        counter.output(3);
        assert_eq!(counter.count().total.output, 3);
        counter.begin("b", tokens(1, 1, 0, 0), 2);
        counter.part(300);
        assert_eq!(counter.count().total.output, 103);
        assert!(counter.correct(tokens(2, 90, 0, 0)).is_possible);
        assert_eq!(counter.count().total.output, 90);
    }

    /// A first process that ended normally, and then a second one.
    fn second_process() -> Counter {
        let mut counter = Counter::default();
        counter.add("a", tokens(10, 1, 100, 50));
        assert!(counter.correct(tokens(10, 70, 100, 50)).is_possible);
        counter.add("b", tokens(5, 1, 150, 20));
        assert_eq!(counter.count().total, tokens(15, 71, 250, 70));
        counter
    }

    #[test]
    fn the_end_of_a_continued_session_may_or_may_not_include_the_start() {
        let expected = tokens(15, 100, 250, 70);
        for reported in [expected, tokens(5, 30, 150, 20)] {
            let mut counter = second_process();
            assert_eq!(
                counter.correct(reported),
                Comparison {
                    counted: tokens(5, 1, 150, 20),
                    reported: tokens(5, 30, 150, 20),
                    is_possible: true,
                }
            );
            assert_eq!(counter.count().total, expected);
        }
    }

    #[test]
    fn a_killed_process_is_neither_lost_nor_counted_twice() {
        // The second process is killed, so only the first one was saved.
        let mut third = Counter::new(second_process().count());
        third.add("c", tokens(1, 1, 170, 5));
        assert!(third.correct(tokens(11, 90, 270, 55)).is_possible);
        // 71 before, and 90 - 70 for the third one.
        assert_eq!(third.count().total, tokens(16, 91, 420, 75));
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
            assert!(!counter.correct(wrong).is_possible, "{wrong:?}");
            assert_eq!(counter.count().total, tokens(15, 71, 250, 70));
            assert_eq!(counter.count().reported, tokens(10, 70, 100, 50));
        }
    }

    /// The input fits, so only the output shows that something is wrong.
    #[test]
    fn exact_output_never_disappears() {
        let mut counter = Counter::default();
        counter.begin("a", tokens(200, 1, 0, 0), 1);
        counter.output(5000);
        let comparison = counter.correct(tokens(200, 1, 0, 0));
        assert!(!comparison.is_possible);
        assert_eq!(comparison.reported, tokens(200, 1, 0, 0));
        assert_eq!(counter.count().total, tokens(200, 5000, 0, 0));

        // Only the estimate is above the last message, and it stays if that is wrong.
        for (output, total, is_possible) in [(5010, 5010, true), (4999, 5100, false)] {
            let mut counter = Counter::default();
            counter.begin("a", tokens(1, 1, 0, 0), 1);
            counter.output(5000);
            counter.begin("b", tokens(1, 0, 0, 0), 2);
            counter.part(300);
            assert_eq!(counter.count().total.output, 5100);
            // With 7 of a helper request.
            let comparison = counter.correct(tokens(9, output, 0, 0));
            assert_eq!(comparison.is_possible, is_possible);
            assert_eq!(counter.count().total, tokens(9, total, 0, 0));
        }

        // Also in a session that continues, whose start was correct.
        let mut counter = second_process();
        counter.output(40);
        assert!(!counter.correct(tokens(15, 109, 250, 70)).is_possible);
        assert_eq!(counter.count().total, tokens(15, 110, 250, 70));

        // A later message never lowers what an earlier one said.
        let mut counter = Counter::default();
        counter.begin("a", tokens(1, 1, 0, 0), 1);
        counter.output(5000);
        counter.output(0);
        // And the output of an answer without input belongs to nobody else.
        counter.begin("b", Tokens::default(), 2);
        counter.output(30);
        assert_eq!(counter.count().total.output, 5030);
    }

    const ESTIMATE: &str = "the tokens for a summary of the conversation are only an estimate";

    fn has_tokens(counter: &Counter, total: Tokens, estimated: Tokens) {
        let count = counter.count();
        assert_eq!((count.total, count.estimated), (total, estimated));
        // The same after a restart of the runner.
        assert_eq!(Counter::new(count).count(), count);
    }

    /// A process with one answer, and then a summary of 1000 tokens with 30 left.
    fn shortened() -> Counter {
        let mut counter = Counter::default();
        counter.begin("a", tokens(10, 1, 100, 50), 1);
        counter.output(20);
        counter.shorten(Some(1000), Some(30));
        has_tokens(&counter, tokens(1010, 50, 100, 50), tokens(1000, 30, 0, 0));
        assert_eq!(counter.doubts(), [ESTIMATE]);
        counter
    }

    #[test]
    fn a_summary_counts_at_once_and_the_end_replaces_the_estimate() {
        // Below and above the estimate. The end can also have no tokens for the summary.
        for reported in [
            tokens(12, 25, 1050, 60),
            tokens(3000, 500, 1050, 60),
            tokens(10, 20, 100, 50),
        ] {
            let mut counter = shortened();
            let comparison = counter.correct(reported);
            // Only the answers are compared.
            assert_eq!(comparison.counted, tokens(10, 20, 100, 50));
            assert!(comparison.is_possible);
            has_tokens(&counter, reported, Tokens::default());
            assert_eq!(counter.doubts(), [""; 0]);
            assert_eq!(counter.count().reported, reported);
        }
    }

    #[test]
    fn several_summaries_count_together() {
        let mut counter = shortened();
        counter.begin("b", tokens(1, 1, 30, 5), 2);
        counter.output(4);
        counter.shorten(Some(2000), Some(40));
        let estimated = tokens(3000, 70, 0, 0);
        has_tokens(&counter, tokens(3011, 94, 130, 55), estimated);
        let reported = tokens(15, 90, 3000, 60);
        assert!(counter.correct(reported).is_possible);
        has_tokens(&counter, reported, Tokens::default());
        // The next process has an estimate of its own.
        counter.shorten(Some(500), Some(6));
        has_tokens(&counter, tokens(515, 96, 3000, 60), tokens(500, 6, 0, 0));
        // This message has both processes, and then the same with only the second one.
        for reported in [tokens(16, 99, 3400, 61), tokens(1, 9, 400, 1)] {
            let mut counter = counter.clone();
            assert!(counter.correct(reported).is_possible);
            has_tokens(&counter, tokens(16, 99, 3400, 61), Tokens::default());
        }
    }

    #[test]
    fn the_estimate_of_a_killed_process_stays() {
        let killed = shortened().count();
        // The next process continues from the log, and its last message does not have the first.
        let mut next = Counter::new(killed);
        assert_eq!(next.doubts(), [ESTIMATE]);
        next.add("b", tokens(1, 1, 30, 5));
        next.shorten(Some(500), Some(6));
        assert!(next.correct(tokens(2, 9, 90, 7)).is_possible);
        let estimated = tokens(1000, 30, 0, 0);
        has_tokens(&next, tokens(1012, 59, 190, 57), estimated);
        assert_eq!(next.doubts(), [ESTIMATE]);

        // Claude Code had saved the first process, so the message has the exact numbers of both.
        let mut next = Counter::new(killed);
        next.add("b", tokens(1, 1, 30, 5));
        let both = tokens(13, 60, 1200, 70);
        assert!(next.correct(both).is_possible);
        has_tokens(&next, both, Tokens::default());
        assert_eq!(next.doubts(), [""; 0]);

        // Nobody can know it if the second of three processes was killed before its first answer.
        let mut first = Counter::default();
        first.add("a", tokens(10, 1, 100, 50));
        first.correct(tokens(10, 20, 100, 50));
        let mut second = Counter::new(first.count());
        second.shorten(Some(1000), Some(30));
        let mut third = Counter::new(second.count());
        third.add("b", tokens(1, 1, 30, 5));
        assert!(third.correct(tokens(11, 25, 130, 55)).is_possible);
        has_tokens(&third, tokens(1011, 55, 130, 55), estimated);
    }

    #[test]
    fn an_impossible_end_replaces_no_estimate() {
        for (wrong, total) in [
            (Tokens::default(), tokens(1010, 50, 100, 50)),
            (tokens(10, 500, 99, 50), tokens(1010, 50, 100, 50)),
            // Only the output is too low. So the rest can have helper requests.
            (tokens(10, 19, 700, 50), tokens(1010, 50, 700, 50)),
        ] {
            let mut counter = shortened();
            assert!(!counter.correct(wrong).is_possible);
            has_tokens(&counter, total, tokens(1000, 30, 0, 0));
            assert_eq!(counter.doubts(), [ESTIMATE]);
        }
    }

    /// After an error, the last message can have only the tokens of the answers, or none.
    #[test]
    fn an_end_without_helper_requests_replaces_no_estimate() {
        let estimated = tokens(1000, 30, 0, 0);
        for (reported, answers) in [
            (tokens(12, 25, 200, 60), tokens(12, 25, 200, 60)),
            (Tokens::default(), tokens(10, 20, 100, 50)),
        ] {
            let mut counter = shortened();
            counter.correct_answers(reported);
            has_tokens(&counter, answers + estimated, estimated);
            assert_eq!(counter.doubts(), [ESTIMATE]);
            // The next process of the agent ends with all of its own tokens.
            counter.add("b", tokens(1, 1, 30, 5));
            assert!(counter.correct(tokens(2, 9, 90, 7)).is_possible);
            has_tokens(
                &counter,
                answers + estimated + tokens(2, 9, 90, 7),
                estimated,
            );
        }
        // A process that failed before its first answer.
        let mut counter = Counter::default();
        counter.shorten(Some(1000), None);
        counter.correct_answers(Tokens::default());
        has_tokens(&counter, tokens(1000, 0, 0, 0), tokens(1000, 0, 0, 0));
        assert_eq!(counter.doubts().len(), 2);
    }

    #[test]
    fn a_summary_without_numbers_is_not_exact_until_the_end() {
        let unknown = "Claude Code did not say how long the conversation was before or after a \
                       summary";
        for (before, after, doubts) in [
            (None, None, &[unknown][..]),
            (Some(1000), None, &[ESTIMATE, unknown]),
            (None, Some(30), &[ESTIMATE, unknown]),
        ] {
            let mut counter = Counter::default();
            counter.begin("a", tokens(1, 1, 0, 0), 1);
            counter.output(2);
            counter.shorten(before, after);
            let estimated = tokens(before.unwrap_or(0), after.unwrap_or(0), 0, 0);
            has_tokens(&counter, tokens(1, 2, 0, 0) + estimated, estimated);
            assert_eq!(counter.doubts(), doubts);
            let mut wrong = counter.clone();
            wrong.correct(Tokens::default());
            assert_eq!(wrong.doubts(), doubts);
            counter.correct(tokens(5, 5, 0, 0));
            assert_eq!(counter.doubts(), [""; 0]);
        }
    }

    #[test]
    fn answers_after_a_correction_count_too() {
        let mut counter = second_process();
        counter.correct(tokens(15, 100, 250, 70));
        counter.add("c", tokens(1, 1, 1, 1));
        assert_eq!(counter.count().total, tokens(16, 101, 251, 71));
    }

    #[test]
    fn the_answers_say_how_long_the_cache_lasts_if_the_end_does_not() {
        let short = |cache_write_5_minutes, cache_write_1_hour| Tokens {
            cache_write_5_minutes,
            cache_write_1_hour,
            ..Tokens::default()
        };
        let mut counter = Counter::default();
        counter.add("a", short(100, 0));
        counter.correct(short(0, 110));
        // Nothing says how long the 10 of a helper request are kept.
        assert_eq!(counter.count().total, short(100, 10));
        counter.add("b", short(30, 0));
        counter.correct(short(0, 140));
        assert_eq!(counter.count().total, short(130, 10));
    }

    #[test]
    fn a_long_wait_writes_the_conversation_again() {
        let mut counter = Counter::default();
        let minutes = |minutes: u64| minutes * 60 * 1000;
        assert_eq!(counter.begin("a", tokens(1, 0, 400, 100), 1), None);
        let at = 1 + minutes(5);
        assert_eq!(counter.begin("b", tokens(1, 0, 500, 50), at), None);
        // Another process of the agent, which continues from the log.
        let mut counter = Counter::new(counter.count());
        let wait = |milliseconds, again| {
            Some(Wait {
                milliseconds,
                again,
            })
        };
        // 550 were in the cache, and 20 are new.
        let at = at + minutes(6);
        let answer = counter.begin("c", tokens(1, 0, 0, 570), at);
        assert_eq!(answer, wait(minutes(6), 550));
        // An hour would not have helped here.
        let at = at + minutes(60);
        let answer = counter.begin("d", tokens(1, 0, 0, 580), at);
        assert_eq!(answer, wait(minutes(60), 0));
    }
}
