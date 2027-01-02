//! The same check of a whole rule set as in `vb generate`, and what a change of the
//! rules does to the work list.
use std::sync::Arc;

use emit::Refusal;
use model::{TargetModel, hide_limit};
use rules::{
    Action, Rule, RuleSet,
    cases::KnownCases,
    compiler::Endless,
    stack_pointer::StackPointer,
    work_list::{Cycle, Cycles, Entry, NoList, State, Warning, WorkList, cycles},
};

use crate::{
    log::Reason,
    proved::{Marked, set_of},
    tools::EntryChange,
    worthwhile::is_combine,
};

/// The work list of a compiler that also has these `combine` rules, and why the generator
/// refuses the others, if it does.
pub fn work_list(
    model: &TargetModel,
    rules: &RuleSet,
    combines: &[Rule],
) -> Result<WorkList, String> {
    let mut list = WorkList::with_combines(model, rules, combines)?;
    ask_generator(model, rules, &mut list);
    Ok(list)
}

/// The same for a run, and whether the generator refuses the rules because of a missing
/// copy or something else. A run must not decide anything because the solver was too slow,
/// so this is an error with a kind of its own.
pub fn review(
    cases: &Arc<KnownCases>,
    rules: &[Marked],
) -> Result<(WorkList, Option<Reason>), (Reason, String)> {
    let model = cases.model;
    // A `combine` rule covers nothing. The generator refuses one whose replacement has an
    // operation that no selection rule covers. `worthwhile::compare` and `lost_costs` find that.
    let rules = &selection(rules)[..];
    let set = set_of(rules);
    let mut list = WorkList::decided_with(cases, &set).map_err(|why| no_list(model, why))?;
    let reason = ask_generator(model, &set, &mut list);
    hide_limit_of_refusal(model, &mut list);
    // This only explains why an entry is open. So a submission is not refused if this has
    // no answer: the answer about the rule itself says the same.
    for (index, names) in waiting(cases, rules, &list).unwrap_or_default() {
        let entry = &mut list.entries[index];
        let names: Vec<_> = names.iter().map(|name| format!("`{name}`")).collect();
        let problem = entry.problem.take();
        let problem = problem.map(|problem| format!(". Without this: {problem}"));
        entry.problem = Some(format!(
            "it would be covered if the result of {} could be in the stack pointer. The solver \
             had no answer in time whether that is right, so the compiler never does it. Help \
             the proof to make it faster, or submit another rule{}",
            names.join(", "),
            problem.unwrap_or_default()
        ));
    }
    Ok((list, reason))
}

/// The rules that choose instructions, so without the `combine` rules.
pub fn selection<'m>(rules: &[Marked<'m>]) -> Vec<Marked<'m>> {
    let selection = rules.iter().filter(|marked| !is_combine(marked.rule()));
    selection.cloned().collect()
}

/// Agents read why the generator refuses the rules. Today, its check asks the solver nothing,
/// so the text has no limit.
fn hide_limit_of_refusal(model: &TargetModel, list: &mut WorkList) {
    let refused = list.refused.take();
    list.refused = refused.map(|error| hide_limit(&error, model.question_limit));
}

/// The entries of the list of these rules that would be covered if every rule without an
/// answer about the stack pointer could move it, with the names of these rules.
pub fn waiting(
    cases: &Arc<KnownCases>,
    rules: &[Marked],
    list: &WorkList,
) -> Result<Vec<(usize, Vec<String>)>, (Reason, String)> {
    let model = cases.model;
    let late = rules.iter().filter(|marked| marked.is_late());
    let late: Vec<_> = late.map(Marked::rule).collect();
    if late.is_empty() {
        return Ok(vec![]);
    }
    let mut set = set_of(rules);
    for (rule, marked) in set.rules.iter_mut().zip(rules) {
        if marked.is_late() {
            rule.moves_sp = Some(StackPointer::May);
        }
    }
    let best = WorkList::decided_with(cases, &set).map_err(|why| no_list(model, why))?;
    let entries = pairs(list, &best)
        .enumerate()
        .filter(|(_, (now, best))| now.state != State::Covered && best.state == State::Covered);
    let entries = entries.map(|(index, (entry, _))| {
        let own = late.iter().filter(|rule| entry.is_for(rule));
        let mut names: Vec<_> = own.map(|rule| rule.name.clone()).collect();
        // Only through a rewrite of another entry.
        if names.is_empty() {
            names = late.iter().map(|rule| rule.name.clone()).collect();
        }
        (index, names)
    });
    Ok(entries.collect())
}

/// Why there is no work list, in words for an agent. So it has no time.
pub fn no_list(model: &TargetModel, why: NoList) -> (Reason, String) {
    match why {
        NoList::NoAnswer(error) => (Reason::NoAnswer, hide_limit(&error, model.question_limit)),
        NoList::Failed(error) => {
            let error = format!("the tool failed, which is not your mistake: {error}");
            (Reason::ToolFailed, error)
        }
        NoList::Refused(error) => (Reason::RuleSet, error),
    }
}

/// Why the new rules are refused because rewrites surely lead back to each other, also if
/// nobody covers their entries yet. `rules` has the new ones already, and `number_of` knows
/// the others. Also a warning for each rewrite, new or not, for which nobody knows this (Q622).
/// It is no reason against the rules.
pub fn endless(
    cases: &Arc<KnownCases>,
    rules: &RuleSet,
    new: &[Rule],
    number_of: impl Fn(&str) -> Option<u64>,
) -> Result<(Vec<(Reason, String)>, Vec<Warning>), (Reason, String)> {
    if !follows_rewrites(new) {
        return Ok((vec![], vec![]));
    }
    let is_new = |name: &String| new.iter().any(|rule| rule.name == *name);
    let Cycles { found, undecided } =
        cycles(cases, rules).map_err(|why| no_list(cases.model, why))?;
    let cycles = found
        .into_iter()
        .filter(|cycle| cycle.rules.iter().any(is_new));
    let explain = |Cycle {
                       rules,
                       start,
                       values,
                   }: Cycle| {
        let mut text = Endless::text(&rules);
        if let Some(values) = values {
            text += &format!(", for example the pattern of `{start}` {values}");
        }
        text += ", and no other rule helps there";
        let others = rules
            .iter()
            .filter(|name| !is_new(name))
            .map(|name| match number_of(name) {
                Some(number) => format!("`{name}` with the number {number}"),
                None => format!("`{name}`"),
            });
        let others: Vec<_> = others.collect();
        if !others.is_empty() {
            text += &format!(
                ". In the run already: {}. Submit something else, or remove or replace one of \
                 these first, if it is for one of your entries",
                others.join(", ")
            );
        }
        (Reason::Breaks, text)
    };
    Ok((cycles.map(explain).collect(), undecided))
}

/// Whether [`endless`] looks at the rewrites again. Without a new one, no cycle is the fault of
/// this change.
pub fn follows_rewrites(new: &[Rule]) -> bool {
    new.iter().any(|rule| match rule.action {
        Action::Rewrite(_) => true,
        // They write nothing by themselves, so no rewrite leads through them.
        Action::Select(_) | Action::Combine(_) => false,
    })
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
/// reason, because a run starts without rules. Only the entries that count are protected.
pub fn objections(
    before: &WorkList,
    (after, reason): (&WorkList, Option<Reason>),
    counts: impl Fn(&Entry) -> bool,
) -> Vec<(Reason, String)> {
    let refused = reason.into_iter().zip(after.refused.iter().cloned());
    let worse = pairs(before, after).filter(|(_, after)| counts(after));
    let worse = worse.filter_map(|(before, after)| {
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
pub fn pairs<'a>(
    before: &'a WorkList,
    after: &'a WorkList,
) -> impl Iterator<Item = (&'a Entry, &'a Entry)> {
    let pairs = before.entries.iter().zip(&after.entries);
    pairs.inspect(|(before, after)| assert_eq!(before.name, after.name))
}

#[cfg(test)]
mod tests {
    use isa_spec::{claim, instruction_semantics::bool_const};
    use model::no_answer;

    use super::*;
    use crate::common::model;

    #[test]
    fn a_refusal_shows_no_limit() {
        let model = model("toymin");
        let mut list = WorkList::new(model, &RuleSet { rules: vec![] }).unwrap();
        hide_limit_of_refusal(model, &mut list);
        assert_eq!(list.refused, None);
        let reason = claim::Reason::TimeLimit(model.question_limit);
        let error = no_answer("toymin", &reason, "it", &bool_const(true));
        assert!(error.contains(" after 60 seconds"), "{error}");
        list.refused = Some(error);
        hide_limit_of_refusal(model, &mut list);
        let shown = list.refused.unwrap();
        assert!(
            shown.contains("the time for one question ran out. "),
            "{shown}"
        );
    }

    #[test]
    fn a_failure_of_the_tool_is_not_called_late() {
        let model = model("toymin");
        for (why, expected) in [
            (NoList::NoAnswer("text".into()), Reason::NoAnswer),
            (NoList::Failed("text".into()), Reason::ToolFailed),
            (NoList::Refused("text".into()), Reason::RuleSet),
        ] {
            let (reason, error) = no_list(model, why);
            assert_eq!(reason, expected);
            assert!(error.ends_with("text"), "{error}");
        }
    }
}
