//! The same check of a whole rule set as in `vb generate`, and what a change of the
//! rules does to the work list.
use emit::Refusal;
use model::TargetModel;
use rules::{
    RuleSet,
    work_list::{Entry, NoList, State, WorkList},
};

use crate::{log::Reason, tools::EntryChange};

/// The work list, and why the generator refuses the rules, if it does.
pub fn work_list(model: &TargetModel, rules: &RuleSet) -> Result<WorkList, String> {
    let mut list = WorkList::new(model, rules)?;
    ask_generator(model, rules, &mut list);
    Ok(list)
}

/// The same for a run, and whether the generator refuses the rules because of a missing
/// copy or something else. A run must not decide anything because the solver was too slow,
/// so this is an error with a kind of its own.
pub fn review(
    model: &TargetModel,
    rules: &RuleSet,
) -> Result<(WorkList, Option<Reason>), (Reason, String)> {
    let mut list = WorkList::decided(model, rules).map_err(|why| match why {
        NoList::NoAnswer(error) => (Reason::NoAnswer, error),
        NoList::Refused(error) => (Reason::RuleSet, error),
    })?;
    let reason = ask_generator(model, rules, &mut list);
    Ok((list, reason))
}

fn ask_generator(model: &TargetModel, rules: &RuleSet, list: &mut WorkList) -> Option<Reason> {
    let refusal = emit::check_rules(model, rules).err();
    let reason = refusal.as_ref().map(|refusal| match refusal {
        Refusal::MissingCopy(_) => Reason::MissingCopy,
        Refusal::Other(_) => Reason::RuleSet,
    });
    list.refused = refusal.map(String::from);
    reason
}

/// What the compiler would fail for.
pub fn missing(list: &WorkList) -> Vec<String> {
    let missing = list.errors().map(|entry| {
        let problem = entry.problem.iter().map(|problem| format!(": {problem}"));
        format!(
            "no rule covers {}{}",
            entry.name,
            problem.collect::<String>()
        )
    });
    missing.collect()
}

/// Why a run does not accept a change: `vb generate` would refuse the rules because of
/// it, or it takes away what was covered. A required entry that is still open is no
/// reason, because a run starts without rules.
pub fn objections(
    before: &WorkList,
    (after, reason): (&WorkList, Option<Reason>),
) -> Vec<(Reason, String)> {
    let refused = reason.into_iter().zip(after.refused.iter().cloned());
    let worse = pairs(before, after).filter_map(|(before, after)| {
        let (reason, what) = match (before.state, after.state) {
            (old, State::Broken) if old != State::Broken => (Reason::Breaks, "would break"),
            (State::Covered, State::Open) => (Reason::Uncovers, "would no longer be covered"),
            // Its problem has the chain of rewrites. What was not covered may become this.
            (State::Covered, State::Undecided) => (
                Reason::Uncovers,
                "is covered now, and the tool could no longer decide whether it is",
            ),
            _ => return None,
        };
        let problem = after.problem.iter().map(|problem| format!(": {problem}"));
        let text = format!("{} {what}{}", after.name, problem.collect::<String>());
        Some((reason, text))
    });
    refused.chain(worse).collect()
}

/// The entries whose state is another one.
pub fn differences(before: &WorkList, after: &WorkList) -> Vec<EntryChange> {
    let changed = pairs(before, after)
        .filter(|(before, after)| before.state != after.state || before.problem != after.problem);
    let changed = changed.map(|(_, after)| EntryChange {
        name: after.name.clone(),
        state: after.state,
        problem: after.problem.clone(),
    });
    changed.collect()
}

/// The entries of an ISA are always the same ones, in the same order.
fn pairs<'a>(
    before: &'a WorkList,
    after: &'a WorkList,
) -> impl Iterator<Item = (&'a Entry, &'a Entry)> {
    let pairs = before.entries.iter().zip(&after.entries);
    pairs.inspect(|(before, after)| assert_eq!(before.name, after.name))
}
