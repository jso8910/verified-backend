//! Q569: if the prover has changed since a run, and refuses one of its rules now, the start of
//! an optimization can search for another rule with the same pattern. Whoever starts it must
//! name the rule. This only chooses a text: nothing here counts as proved, and
//! [`super::start_from`] proves the new rule like all others.
use std::time::Duration;

use ::search::{Limits, Progress, Versions, find_and_measure, pattern::patterns};
use model::TargetModel;
use rules::RuleSet;

use crate::{
    answers::Answers,
    log::{Event, Line, Optimizes, SearchedAgain, StartRule},
    proved::{Logged, contradiction_in_search, refused_now},
    run::Settings,
};

/// As in the search of a run. The same number is in `find` in `crates/search/src/found.rs`, so
/// both must change together.
const INSTRUCTIONS: usize = 2;

/// What the start has instead of one rule of the run.
pub(super) struct Replacement {
    /// The place of the old rule.
    index: usize,
    again: SearchedAgain,
}

impl Replacement {
    /// `first` must have the rules of the run.
    pub fn put_into(self, first: &mut Optimizes) {
        let Self { index, again } = self;
        first.steps.remove(&again.old_name);
        first.rules[index] = StartRule {
            text: again.new.clone(),
            // The first line of this optimization has it.
            line: 0,
            optimization: Some(again.optimization.clone()),
        };
        first.searched_again = Some(again);
    }
}

/// Searches for the pattern of the rule `old`, with the limits of the search of the run.
/// `rules` are those after `lines`, the log of the run, and `answers` what it says about them.
///
/// `None` if this must not happen: only a rule that is wrong now counts, and only if the log
/// says that other versions of the prover have proved it. The caller then proves the old rule
/// again like all others, and that says what is the matter.
pub(super) fn search_again(
    model: &TargetModel,
    (run, name): (&str, &str),
    (lines, rules): (&[Line], &[Logged]),
    old: &str,
    answers: &Answers,
    settings: &Settings,
) -> Result<Option<Replacement>, String> {
    let index = rules.iter().position(|rule| rule.name == old);
    let index = index.ok_or_else(|| format!("the run {run} has no rule named `{old}`"))?;
    let rule = &rules[index];
    let prover = Versions::current();
    let provers: Option<Vec<_>> = answers.proved_by(&rule.text).collect();
    let others = provers.filter(|all| !all.contains(&&prover));
    let Some(&old_prover) = others.as_ref().and_then(|all| all.last()) else {
        return Ok(None);
    };
    let Some(reason) = refused_now(model, rule, answers, settings) else {
        return Ok(None);
    };
    let (new_name, new) = find(model, lines, rules, rule).map_err(|why| {
        format!(
            "the prover refuses the rule `{old}` of the run {run} now ({reason}), and the search \
             for another one did not work: {why}"
        )
    })?;
    let again = SearchedAgain {
        optimization: name.into(),
        old_name: old.into(),
        old: StartRule {
            text: rule.text.clone(),
            line: rule.call,
            optimization: None,
        },
        reason,
        old_prover: old_prover.clone(),
        prover,
        lines_of_run: lines.len() as u64,
        new_name,
        new,
    };
    Ok(Some(Replacement { index, again }))
}

/// The name and the text of the best rule that the search proves for the pattern of `old`.
fn find(
    model: &TargetModel,
    lines: &[Line],
    rules: &[Logged],
    old: &Logged,
) -> Result<(String, String), String> {
    let searched = lines.iter().rev().find_map(|line| match &line.event {
        Event::Searched(searched) => Some(searched),
        _ => None,
    });
    let searched = searched.ok_or("the run had no search, so nobody knows with which limits")?;
    let pattern_limit = searched.pattern_limit_seconds;
    let limits = Limits {
        candidate: Duration::from_secs(searched.limit_seconds),
        pattern: Duration::from_secs(
            pattern_limit.ok_or("the log of the run does not have the limits of its search")?,
        ),
    };
    let wanted = match &RuleSet::parse(model, &old.text)?.rules[..] {
        [rule] => rule.pattern.text(model),
        _ => return Err("its text is not one rule".into()),
    };
    let mut patterns = patterns();
    patterns.retain(|pattern| pattern.node.text(model) == wanted);
    if patterns.is_empty() {
        return Err(format!("it does not look for the pattern {wanted}"));
    }
    let quiet = Progress::quiet();
    let found = find_and_measure(model, &patterns, INSTRUCTIONS, limits, &quiet);
    // It is about no rule of the run, so only this error says it.
    let (found, _) = found.map_err(|error| match prover::is_contradiction(&error) {
        true => contradiction_in_search(&error).reason,
        false => error,
    })?;
    // The best one comes first.
    let Some(text) = found.rules().next() else {
        let undecided = found.compared.iter().map(|one| one.undecided.len());
        return Err(format!(
            "nothing is proved for the pattern {wanted}, and {} candidates are not decided",
            undecided.sum::<usize>()
        ));
    };
    let set = RuleSet::parse(model, text)?;
    let mut rule = set
        .rules
        .into_iter()
        .next()
        .ok_or("it found an empty text")?;
    let first = rule.name.clone();
    let mut count = 1;
    while rules.iter().any(|known| known.name == rule.name) {
        count += 1;
        rule.name = format!("{first}.{count}");
    }
    // Exactly as a log is read, because origins are compared as texts.
    let split = RuleSet::split(model, &rule.text(model)).map_err(String::from)?;
    let (text, rule) = split.into_iter().next().ok_or("it found an empty text")?;
    Ok((rule.name, text))
}
