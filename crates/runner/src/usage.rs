//! What Claude Code answers to `/usage`. A run only starts if every line is one of the
//! forms here, so that a new line about paid usage is never overlooked.
//!
//! The forms are from version 2.1.358, on 30 December 2026.

/// The first line.
const SUBSCRIPTION: &str =
    "You are currently using your subscription to power your Claude Code usage";
/// Then come the limits, once each.
const SESSION: &str = "Current session:";
const ALL_MODELS: &str = "all models";
/// Then come statistics about the sessions on this computer, or nothing.
const STATISTICS: &str = "What's contributing to your usage?";
const APPROXIMATE: &str = "Approximate · sessions on this machine only · shares overlap";
const TIMES: [&str; 2] = ["Last 24h", "Last 7d"];

/// Fails unless the answer says that a subscription is used, and nothing else. The error
/// has the line that is the reason.
pub fn check(text: &str) -> Result<(), String> {
    let mut lines = text
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.is_empty());
    if let Some(line) = lines.clone().find(|line| is_about_paying(line)) {
        return Err(format!("this line is about paid usage: {line:?}"));
    }
    let unknown = |line: &str| Err(format!("this line is not known: {line:?}"));
    match lines.next() {
        Some(SUBSCRIPTION) => {}
        Some(line) => return unknown(line),
        None => return Err("the answer is empty".into()),
    }
    let (mut sessions, mut weeks) = (0, 0);
    for line in lines.by_ref().take_while(|line| *line != STATISTICS) {
        match limited_models(line) {
            _ if line.starts_with(SESSION) => sessions += 1,
            Some(ALL_MODELS) => weeks += 1,
            Some(_) => {}
            None => return unknown(line),
        }
    }
    if (sessions, weeks) != (1, 1) {
        return Err(format!(
            "there must be one line for the session and one for the week of all models, and \
             not {sessions} and {weeks}"
        ));
    }
    match lines.find(|line| !is_statistic(line)) {
        Some(line) => unknown(line),
        None => Ok(()),
    }
}

fn is_about_paying(line: &str) -> bool {
    let lower = line.to_lowercase();
    let words = lower.split(|c: char| !c.is_alphanumeric());
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    let is_paid = |word: &&str| ["credit", "credits", "overage", "overages"].contains(word);
    words.iter().any(is_paid) || words.windows(2).any(|pair| pair == ["extra", "usage"])
}

/// The name in a line such as `Current week (Fable): 0% used · resets Dec 31`.
fn limited_models(line: &str) -> Option<&str> {
    let (name, rest) = line.strip_prefix("Current week (")?.split_once("): ")?;
    let (percent, rest) = rest.split_once("% used")?;
    let is_whole_word = rest.is_empty() || rest.starts_with(' ');
    let is_name = !name.trim().is_empty() && !name.contains(['(', ')']);
    (is_number(percent) && is_whole_word && is_name).then_some(name)
}

/// Any text is accepted in a tip, but only in these forms ("The runner" in
/// `docs/decisions.md`).
fn is_statistic(line: &str) -> bool {
    if line == APPROXIMATE {
        return true;
    }
    if let Some(entry) = line.strip_prefix("  ") {
        // `  82%  A hint` or `  Top subagents: general-purpose 74%`
        let hint = entry.split_once("%  ");
        let top = entry
            .strip_prefix("Top ")
            .and_then(|top| top.split_once(": "));
        return hint.is_some_and(|(percent, text)| is_number(percent) && !text.is_empty())
            || top.is_some_and(|(kind, text)| !kind.trim().is_empty() && !text.is_empty());
    }
    // `Last 24h · 10342 requests · 33 sessions`
    let parts: Vec<_> = line.split(" · ").collect();
    let [time, requests, sessions] = parts[..] else {
        return false;
    };
    let counts = |part: &str, what: &str| {
        let count = part.split_once(' ');
        count.is_some_and(|(count, unit)| {
            is_number(count) && unit.strip_suffix('s').unwrap_or(unit) == what
        })
    };
    TIMES.contains(&time) && counts(requests, "request") && counts(sessions, "session")
}

fn is_number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A real answer, with other numbers in the statistics.
    const REAL: &str = "\
You are currently using your subscription to power your Claude Code usage

Current session: 26% used · 1h 53m of 5h · resets Dec 30, 2pm (America/Chicago)
Current week (all models): 59% used · day 7 of 7 · resets Dec 31, 9am (America/Chicago)
Current week (Fable): 0% used · resets Dec 31, 9am (America/Chicago)

What's contributing to your usage?
Approximate · sessions on this machine only · shares overlap

Last 24h · 1200 requests · 12 sessions
  100%  Review sessions active over many hours · whole sessions with requests in 8 or more separate hours
  80%  Start fresh when you switch tasks · run /clear
  70%  Check which model \"general-purpose\" subagents use
  Top subagents: general-purpose 70%

Last 7d · 3400 requests · 1 session
  10%  Compact before you step away · run /compact
  Top skills: /code-review 1%
  Top subagents: general-purpose 70%, fork 1%
";

    fn without(start: &str) -> String {
        let lines = REAL.lines().filter(|line| !line.starts_with(start));
        lines.collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn the_real_answer_is_accepted() {
        assert_eq!(check(REAL), Ok(()));
        assert_eq!(check(&without("Current week (Fable)")), Ok(()));
        let (limits, _) = REAL.split_once(STATISTICS).unwrap();
        assert_eq!(check(limits), Ok(()));
        let another = format!("{limits}Current week (New 7): 100% used");
        assert_eq!(check(&another), Ok(()));
    }

    #[test]
    fn the_limits_that_everybody_has_are_there_once() {
        for start in ["You are", "Current session", "Current week (all"] {
            assert!(check(&without(start)).is_err(), "{start}");
            let line = REAL.lines().find(|line| line.starts_with(start)).unwrap();
            let twice = REAL.replace(line, &format!("{line}\n{line}"));
            assert!(check(&twice).is_err(), "{start}");
        }
        assert!(check("").is_err());
    }

    #[test]
    fn an_unknown_line_is_refused_and_shown() {
        let refuses = |before: &str, line: &str| {
            let text = REAL.replacen(before, &format!("{line}\n{before}"), 1);
            assert_ne!(text, REAL);
            let error = check(&text).unwrap_err();
            assert!(error.contains(&format!("{line:?}")), "{line}: {error}");
        };
        for line in [
            "Current month (Fable): 0% used",
            "Current week (): 0% used",
            "Current week (Fable): unlimited",
            "Current week (Fable): % used",
            "Current week (Fable): 0% usedup",
            "Current week (Fable: 0% used",
            "Current week Fable: 0% used",
            // Only after their heading.
            "  80%  Start fresh",
            APPROXIMATE,
        ] {
            refuses("Current week (Fable)", line);
        }
        for line in [
            "Paid usage is on",
            "80%  Start fresh",
            "  80% Start fresh",
            "  x%  Start fresh",
            "  Status: paid",
            "  Top : 1%",
            "  Top skills",
            "  Topmost skills: 1%",
            "Last 30d · 1 request · 1 session",
            "Last 7d · 1 request",
            "Last 7d · 1 request · 1 dollar",
            "Last 7d · many requests · 1 session",
            "Current week (Haiku): 0% used",
            STATISTICS,
        ] {
            refuses("Last 7d", line);
        }
    }

    /// Also in lines that are known otherwise.
    #[test]
    fn nothing_may_be_about_paid_usage() {
        for words in ["credit", "Credits", "OVERAGE", "Extra Usage", "extra-usage"] {
            for line in [
                format!("Current week ({words}): 0% used"),
                format!("Current week (Fable): 0% used · then {words}"),
            ] {
                let error = check(&REAL.replace("Current week (Fable): 0% used", &line));
                assert!(error.unwrap_err().contains("paid usage"), "{line}");
            }
            for line in [
                format!("  80%  Switch off {words}"),
                format!("  Top skills: {words} 1%"),
            ] {
                let error = check(&format!("{REAL}{line}\n")).unwrap_err();
                assert!(error.contains("paid usage"), "{error}");
                assert!(error.contains(words), "{error}");
            }
        }
    }
}
