//! What a run did, for a person.
use std::fmt::{self, Display, Formatter};

use harness::{SearchSummary, log::Tokens};

use crate::{Outcome, SecondAttempts};

pub mod optimization;

impl Display for Outcome {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        match self.is_budget_used {
            true => writeln!(f, "The budget is used up, so the run stopped.")?,
            false if self.given_out == 0 => writeln!(f, "No entry was left for agents.")?,
            false => writeln!(f, "Agents worked on all entries.")?,
        }
        writeln!(f, "Entries that agents got: {}.", self.given_out)?;
        match &self.search {
            None => writeln!(
                f,
                "Setting: without the search. Nothing looked for rules before the agents started."
            )?,
            Some(SearchSummary {
                found,
                left_out,
                undecided,
                covered,
            }) => writeln!(
                f,
                "The search without an LLM found {found} rules, and {left_out} of them were left \
                 out. {undecided} candidates were not decided. Before the agents started, its rules \
                 covered {} entries.",
                covered.len()
            )?,
        }
        if !self.named_but_covered.is_empty() {
            list(
                f,
                "Named with --entries, but given to nobody, because the search covered them:",
                &self.named_but_covered,
            )?;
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
                 answers and the estimates for summaries count, so other helper requests can be \
                 missing.",
                self.wrong_ends
            )?;
        }
        if self.uncertain_ends > 0 {
            writeln!(f, "{}.", uncertain_ends(self.uncertain_ends))?;
        }
        Ok(())
    }
}

/// That the count is not exact, without a full stop.
pub fn uncertain_ends(processes: usize) -> String {
    format!(
        "Processes after which the count of tokens was not exact: {processes}. The log says why \
         (`count_uncertain`)"
    )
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
            search: Some(SearchSummary {
                found: 21,
                left_out: 22,
                undecided: 23,
                covered: ["a", "b"].map(str::to_owned).into(),
            }),
            named_but_covered: vec!["`or`".into()],
            given_out: 24,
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
            uncertain_ends: 2,
            waits: 4,
            spent_with_one_hour: 900.0,
        };
        let text = outcome.to_string();
        for part in [
            "budget is used up",
            "Setting: only required entries.",
            "Entries that agents got: 24.",
            "found 21 rules, and 22 of them were left out. 23 candidates were not decided. Before \
             the agents started, its rules covered 2 entries.",
            "given to nobody, because the search covered them:\n- `or`\n",
            "- no rule covers `add`",
            "- `sub`: too hard",
            "Weighted tokens: 1000. Input 11, output 12, read from the cache 13, written to it \
             for 5 minutes 14 and for 1 hour 15.",
            "2 of 5 entries solved, for 300 weighted",
            "more than 5 minutes: 4.",
            "have cost 900 weighted",
            "cheaper",
            "impossible numbers of tokens: 1.",
            "count of tokens was not exact: 2. The log says why",
        ] {
            assert!(text.contains(part), "{part} is missing in {text}");
        }
        outcome.is_budget_used = false;
        outcome.only_required = false;
        outcome.search = None;
        outcome.named_but_covered.clear();
        outcome.spent_with_one_hour = 1000.0;
        outcome.missing.clear();
        outcome.wrong_ends = 0;
        outcome.uncertain_ends = 0;
        let text = outcome.to_string();
        assert!(text.contains("Nothing is missing"));
        assert!(text.contains("Agents worked on all entries."));
        assert!(text.contains("Setting: without the search."));
        for part in [
            "budget is",
            "only required",
            "cheaper",
            "impossible",
            "not exact",
            "--entries",
            "The search",
        ] {
            assert!(!text.contains(part), "{part} is in {text}");
        }
        outcome.given_out = 0;
        let text = outcome.to_string();
        assert!(text.contains("No entry was left for agents."));
        assert!(!text.contains("Agents worked"));
    }
}
