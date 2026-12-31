//! What a run did, for a person.
use std::fmt::{self, Display, Formatter};

use harness::log::Tokens;

use crate::{Outcome, SecondAttempts};

impl Display for Outcome {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        match self.is_budget_used {
            true => writeln!(f, "The budget is used up, so the run stopped.")?,
            false => writeln!(f, "Agents worked on all entries.")?,
        }
        if self.only_required {
            writeln!(
                f,
                "Setting: only required entries. Optional ones were given out only if the \
                 compiler would fail."
            )?;
        }
        for (before, after) in &self.budget_raises {
            writeln!(
                f,
                "The designer raised the budget from {before} to {after} weighted tokens."
            )?;
        }
        match self.missing.is_empty() {
            true => writeln!(f, "Nothing is missing.")?,
            false => list(f, "Still missing:", &self.missing)?,
        }
        let given_up = self.given_up.iter();
        let given_up: Vec<_> = given_up
            .map(|(name, why)| format!("{name}: {why}"))
            .collect();
        if !given_up.is_empty() {
            list(f, "Given up by agents:", &given_up)?;
        }
        writeln!(
            f,
            "Weighted tokens: {:.0}. {}",
            self.spent,
            kinds(self.tokens)
        )?;
        writeln!(f, "{}", self.second)?;
        writeln!(
            f,
            "Waits of more than 5 minutes: {}. With a cache of 1 hour, the run would have cost \
             {:.0} weighted tokens.",
            self.waits, self.spent_with_one_hour
        )?;
        if self.spent_with_one_hour < self.spent {
            writeln!(f, "That is cheaper, so propose it as the default.")?;
        }
        if self.wrong_ends > 0 {
            writeln!(
                f,
                "Processes whose last message had impossible numbers of tokens: {}. Only their \
                 answers count, so helper requests can be missing.",
                self.wrong_ends
            )?;
        }
        Ok(())
    }
}

/// The tokens of each kind.
pub fn kinds(tokens: Tokens) -> String {
    format!(
        "Input {}, output {}, read from the cache {}, written to it for 5 minutes {} and for 1 \
         hour {}.",
        tokens.input,
        tokens.output,
        tokens.cache_read,
        tokens.cache_write_5_minutes,
        tokens.cache_write_1_hour,
    )
}

impl Display for SecondAttempts {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        let Self {
            entries,
            solved,
            spent,
        } = self;
        write!(
            f,
            "Second attempts: {solved} of {entries} entries solved, for {spent:.0} weighted \
             tokens."
        )
    }
}

fn list(f: &mut Formatter, title: &str, lines: &[String]) -> fmt::Result {
    writeln!(f, "{title}")?;
    lines.iter().try_for_each(|line| writeln!(f, "- {line}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_says_what_is_missing_and_what_everything_cost() {
        let mut outcome = Outcome {
            only_required: true,
            is_budget_used: true,
            budget_raises: vec![],
            missing: vec!["no rule covers `add`".into()],
            given_up: vec![("`sub`".into(), "too hard".into())],
            tokens: Tokens {
                input: 11,
                output: 12,
                cache_read: 13,
                cache_write_5_minutes: 14,
                cache_write_1_hour: 15,
            },
            spent: 1000.0,
            second: SecondAttempts {
                entries: 5,
                solved: 2,
                spent: 300.0,
            },
            wrong_ends: 1,
            waits: 4,
            spent_with_one_hour: 900.0,
        };
        let text = outcome.to_string();
        for part in [
            "budget is used up",
            "Setting: only required entries.",
            "- no rule covers `add`",
            "- `sub`: too hard",
            "Weighted tokens: 1000. Input 11, output 12, read from the cache 13, written to it \
             for 5 minutes 14 and for 1 hour 15.",
            "2 of 5 entries solved, for 300 weighted",
            "more than 5 minutes: 4.",
            "have cost 900 weighted",
            "cheaper",
            "impossible numbers of tokens: 1.",
        ] {
            assert!(text.contains(part), "{part} is missing in {text}");
        }
        outcome.is_budget_used = false;
        outcome.only_required = false;
        outcome.spent_with_one_hour = 1000.0;
        outcome.missing.clear();
        outcome.wrong_ends = 0;
        let text = outcome.to_string();
        assert!(text.contains("Nothing is missing"));
        for part in ["budget is", "only required", "cheaper", "impossible"] {
            assert!(!text.contains(part), "{part} is in {text}");
        }
    }
}
