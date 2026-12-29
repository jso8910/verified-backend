//! The same check of a whole rule set as in `vb generate`, and what a change of the
//! rules does to the work list.
use model::TargetModel;
use rules::{
    RuleSet,
    work_list::{Entry, State, WorkList},
};

use crate::tools::EntryChange;

/// The work list, and why the generator refuses the rules, if it does.
pub fn work_list(model: &TargetModel, rules: &RuleSet) -> Result<WorkList, String> {
    let mut list = WorkList::new(model, rules)?;
    list.refused = emit::check_rules(model, rules).err();
    Ok(list)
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
pub fn objections(before: &WorkList, after: &WorkList) -> Vec<String> {
    let refused = after.refused.iter().cloned();
    let worse = pairs(before, after).filter_map(|(before, after)| {
        let what = match (before.state, after.state) {
            (old, State::Broken) if old != State::Broken => "would break",
            (State::Covered, State::Open) => "would no longer be covered",
            _ => return None,
        };
        let problem = after.problem.iter().map(|problem| format!(": {problem}"));
        Some(format!(
            "{} {what}{}",
            after.name,
            problem.collect::<String>()
        ))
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
