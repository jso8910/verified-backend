//! What the tool does with the rules of the start before the first agent begins (Q644). Rules
//! for an operation that LLVM can replace anyway can make the programs worse. So it tries the
//! rules without those of one such operation at a time, and measures all programs. They go if
//! both means get better and nothing fails. The largest gain goes first. Then it tries all
//! others again, until a round finds nothing.
//!
//! Nothing here knows which rules are bad, and no LLM is asked. What happens next follows only
//! from the lines of the log, so it does not matter where the program is killed.
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZero,
    sync::Arc,
    thread,
    time::Duration,
};

use ::search::try_in_parallel;
use model::TargetModel;
use rules::{
    Rule, RuleSet,
    cases::KnownCases,
    stack_pointer::StackPointer,
    work_list::{Entry, State, WorkList},
};

use super::{ChangedBy, Happened, MEASURE_AGAIN, Optimization, Tried};
use crate::{
    accepting::{Case, Gain, No, decide},
    compiler::{Failed, Which, about_the_rules},
    log::{Measurement, Optimizes, Reason, TriedWithout, WithoutRules},
    measuring::{deciding, missing_function},
    proved::{Marked, Rules, preview, set_of},
    review::{missing, pairs, review, selection, waiting},
    shared::fitting_beside,
    texts::answer as text,
    tools::{RemovedAtStart, RemovedRules},
};

/// What the log says about these tries.
#[derive(Default)]
pub struct Tries {
    /// Whether this optimization tries them at all.
    are_wanted: bool,
    have_ended: bool,
    /// Those with the accepted rules, by their line.
    done: BTreeMap<u64, TriedWithout>,
    /// The rules of the start by their names, as long as the tool can remove one.
    at_start: BTreeMap<String, Rule>,
    removed: Vec<Removed>,
}

/// The removed rules of one operation.
struct Removed {
    /// For the left sides, which say in whose area they would be.
    rules: Vec<Rule>,
    shown: RemovedRules,
}

/// What comes next.
pub enum Next<'a> {
    Try(Vec<Operation>),
    /// The rules of this line go.
    Remove(u64, &'a TriedWithout),
    /// Nothing else has to go, or the tries have ended already.
    End,
}

/// An operation that LLVM can replace, and has rules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Operation {
    /// The index of its first entry in the work list.
    place: usize,
    entries: Vec<String>,
    /// In the order of the rules.
    rules: Vec<String>,
}

/// Why the rules of an operation stay.
#[derive(Debug, PartialEq, Eq)]
enum Stays {
    /// See [`WithoutRules::Needed`].
    Needed,
    WrongResult,
    Refused(No),
    /// One of the two means does not get better.
    NotBetter,
}

/// Why a try has no result.
enum NotTried {
    Stopped,
    /// The optimization must not go on without it.
    Failed(String),
}

impl From<String> for NotTried {
    fn from(why: String) -> Self {
        Self::Failed(why)
    }
}

/// The work list of some rules, or why the compiler would fail for something.
type Checked = Result<WorkList, Vec<String>>;

/// The accepted rules during one round.
struct Round<'m> {
    rules: Vec<Marked<'m>>,
    set: RuleSet,
    version: u64,
    list: Arc<WorkList>,
}

impl Tries {
    pub fn new(model: &TargetModel, start: &Optimizes) -> Self {
        let are_wanted = start.tries_start_rules;
        let rules = start.rules.iter().filter(|_| are_wanted);
        // The optimization could not begin with a text that is no rule.
        let rules = rules.filter_map(|rule| RuleSet::parse(model, &rule.text).ok());
        let rules = rules.flat_map(|set| set.rules);
        Self {
            are_wanted,
            at_start: rules.map(|rule| (rule.name.clone(), rule)).collect(),
            ..Self::default()
        }
    }

    /// Whether no agent can begin yet.
    pub fn go_on(&self) -> bool {
        self.are_wanted && !self.have_ended
    }

    pub fn follow(&mut self, line: u64, happened: &Happened) {
        match happened {
            Happened::TriedWithout(tried) => {
                self.done.insert(line, (**tried).clone());
            }
            Happened::StartRulesTried => {
                self.have_ended = true;
                self.at_start.clear();
            }
            _ => {}
        }
    }

    /// The change names this line. The results so far were about other rules.
    pub fn rules_changed(&mut self, line: u64) {
        let tried = self.done.remove(&line);
        self.done.clear();
        let Some(TriedWithout {
            entries,
            rules: names,
            result: WithoutRules::Measured(Measurement::Compared(compared)),
            ..
        }) = tried
        else {
            return;
        };
        let [cycles_at_o2, bytes_at_os] = deciding(&compared);
        let rules = names.iter().filter_map(|name| self.at_start.remove(name));
        self.removed.push(Removed {
            rules: rules.collect(),
            shown: RemovedRules {
                operation: entries.join(", "),
                rules: names,
                cycles_at_o2,
                bytes_at_os,
            },
        });
    }

    /// What agents hear about the removed rules, if they want one of an operation: then all of
    /// it, because the means are about all of its rules together. The answer has at most this
    /// many characters, and `used` counts them.
    pub fn removed(
        &self,
        is_wanted: impl Fn(&Rule) -> bool,
        most: usize,
        used: &mut usize,
    ) -> Option<RemovedAtStart> {
        let wanted = self.removed.iter();
        let wanted = wanted.filter(|removed| removed.rules.iter().any(&is_wanted));
        let wanted: Vec<_> = wanted.map(|removed| removed.shown.clone()).collect();
        let count = wanted.len();
        let operations = fitting_beside(wanted.into_iter(), most, used);
        (count > 0).then(|| RemovedAtStart {
            left_out: count - operations.len(),
            operations,
            note: text("removed before the agents"),
        })
    }

    /// `list` belongs to these rules.
    pub fn next(&self, list: &WorkList, rules: &Rules) -> Next<'_> {
        if !self.go_on() {
            return Next::End;
        }
        let all = operations(list, &rules.marked());
        let is_done = |one: &Operation| self.done.values().any(|done| done.rules == one.rules);
        let (done, left): (Vec<_>, Vec<_>) = all.into_iter().partition(is_done);
        if !left.is_empty() {
            return Next::Try(left);
        }
        // In the order of the work list, because two can have the same gain, and their lines are
        // in the order in which their measurements ended.
        let results = done.iter().filter_map(|one| {
            let mut lines = self.done.iter();
            let (line, tried) = lines.find(|(_, done)| done.rules == one.rules)?;
            Some((gain(&tried.result).ok()?, *line, tried))
        });
        // The first one of those with the same gain.
        match results.min_by(|(one, ..), (other, ..)| one.compare(other)) {
            Some((_, line, tried)) => Next::Remove(line, tried),
            None => Next::End,
        }
    }
}

/// The operations whose rules can go, in the order of the work list. One with a required entry
/// is not among them, because its rules can be for that one. Several entries can be about the
/// same operation, and then have the same rules.
fn operations(list: &WorkList, rules: &[Marked]) -> Vec<Operation> {
    let rules = selection(rules);
    let mut all: Vec<Operation> = vec![];
    for (place, entry) in list.entries.iter().enumerate() {
        let own = rules.iter().map(Marked::rule);
        let own: Vec<_> = own.filter(|rule| entry.is_for(rule)).collect();
        let Some(first) = own.first() else {
            continue;
        };
        let mut same = list.entries.iter().filter(|other| other.is_for(first));
        if same.any(|other| other.is_required) {
            continue;
        }
        let own: Vec<_> = own.iter().map(|rule| rule.name.clone()).collect();
        match all.iter_mut().find(|other| other.rules == own) {
            Some(other) => other.entries.push(entry.name.clone()),
            None => all.push(Operation {
                place,
                entries: vec![entry.name.clone()],
                rules: own,
            }),
        }
    }
    all
}

/// How much better the programs get. This is the only place that decides which rules go.
fn gain(result: &WithoutRules) -> Result<Gain, Stays> {
    let measured = match result {
        WithoutRules::Needed(_) => return Err(Stays::Needed),
        WithoutRules::Measured(measured) => measured,
    };
    let compared = match measured {
        _ if !measured.wrong_results().is_empty() => return Err(Stays::WrongResult),
        Measurement::Compared(compared) => compared,
        // Without a wrong result, neither is ever in the log.
        Measurement::NotBuilt | Measurement::ToolFailed { .. } => {
            return Err(Stays::Refused(No::Failed));
        }
    };
    let case = Case {
        programs: &compared.programs,
        has_new: false,
        missing: &[],
        lost_functions: &compared.broken_functions,
        limited_functions: &compared.limited_functions,
        seen: None,
        // If no program notices it, nothing gets better.
        is_right_by_costs: true,
    };
    decide(&case).map_err(Stays::Refused)?;
    Gain::of(&compared.programs).ok_or(Stays::NotBetter)
}

/// Why the tool did not remove these rules, for people. None if both means get better without
/// them, so that they go as soon as they have the largest gain.
pub fn why_rules_stay(tried: &TriedWithout) -> Option<String> {
    let compared = match &tried.result {
        WithoutRules::Measured(Measurement::Compared(compared)) => Some(compared),
        _ => None,
    };
    let why = match gain(&tried.result).err()? {
        Stays::Needed => match &tried.result {
            WithoutRules::Needed(why) => format!("the compiler needs them: {}", why.join("; ")),
            WithoutRules::Measured(_) => unreachable!("only what was not measured is needed"),
        },
        Stays::WrongResult => format!("wrong result: {}", tried.wrong_results().join(", ")),
        Stays::Refused(No::StepLimit) => {
            "without them, the compiler reaches its limit of combining steps".into()
        }
        Stays::Refused(No::Failed) => {
            let failures = compared.map(|compared| compared.failures());
            let failures = failures.unwrap_or_default().into_iter();
            let failures = failures.map(|one| {
                let rules = match one.is_new {
                    true => "without them",
                    false => "with them",
                };
                format!("{} at {} {rules}", one.program, one.level)
            });
            let failures: Vec<_> = failures.collect();
            format!("a program failed: {}", failures.join(", "))
        }
        Stays::Refused(No::LostFunction) => {
            let functions = compared.iter().flat_map(|one| &one.broken_functions);
            let functions: Vec<_> = functions.map(|function| &*function.name).collect();
            let functions = functions.join(", ");
            format!("without them, library functions do not compile: {functions}")
        }
        Stays::Refused(No::NoMean) => "there are no means that can be compared exactly".into(),
        Stays::Refused(No::Slower | No::Larger) | Stays::NotBetter => {
            "not both means get better without them".into()
        }
        // For new rules, for a result that an agent saw, or decided before the measurement.
        Stays::Refused(
            why @ (No::Missing | No::WorseThanSeen | No::NotNoticed | No::NotBetter),
        ) => {
            format!("the comparison says no: {why:?}")
        }
    };
    Some(why)
}

/// The first library function that failed although the rules are not the reason, for example
/// because there was not enough memory. For a program, [`crate::measuring::Measurer`] finds
/// this itself.
fn stopped_function(failed: impl IntoIterator<Item = (String, String)>) -> Option<String> {
    let mut failed = failed.into_iter();
    let stopped = failed.find(|(_, why)| about_the_rules(why).is_none())?;
    Some(missing_function(&stopped))
}

/// Asks once more if the solver had no answer or the tool failed.
fn twice<T>(ask: impl Fn() -> Result<T, (Reason, String)>) -> Result<T, (Reason, String)> {
    ask().or_else(|(reason, why)| match reason {
        Reason::NoAnswer | Reason::ToolFailed => ask(),
        _ => Err((reason, why)),
    })
}

/// The rules without those with these names, and what the tool finds out about them. An error if
/// the solver has no answer, also the second time. `limit` is for one question about the stack
/// pointer.
fn describe<'m>(
    cases: &Arc<KnownCases<'m>>,
    limit: Duration,
    rules: Vec<Marked<'m>>,
    removed: &[String],
) -> Result<(RuleSet, Checked), String> {
    let after = preview(rules, removed, vec![])?;
    Ok((set_of(&after), check(cases, limit, after)?))
}

/// The second part of [`describe`].
fn check<'m>(
    cases: &Arc<KnownCases<'m>>,
    limit: Duration,
    rules: Vec<Marked<'m>>,
) -> Result<Checked, String> {
    let list = match twice(|| review(cases, &rules)) {
        Ok((list, _)) => list,
        Err((Reason::NoAnswer | Reason::ToolFailed, why)) => return Err(why),
        Err((_, why)) => return Ok(Err(vec![why])),
    };
    let why: Vec<_> = missing(&list)
        .into_iter()
        .chain(list.refused.clone())
        .collect();
    if why.is_empty() {
        return Ok(Ok(list));
    }
    let late = twice(|| late_rules(cases, &rules, &list)).map_err(|(_, why)| why)?;
    if late.is_empty() {
        return Ok(Err(why));
    }
    let ask = |marked: Marked<'m>| match late.contains(&marked.rule().name) {
        true => marked.ask_again(limit).map_err(|why| why.to_string()),
        false => Ok(marked),
    };
    let rules = rules.into_iter().map(ask).collect::<Result<Vec<_>, _>>()?;
    for rule in rules.iter().map(Marked::rule) {
        let name = &rule.name;
        match rule.moves_sp {
            _ if !late.contains(name) => {}
            None | Some(StackPointer::MustNot) => {}
            Some(StackPointer::Unknown) => {
                return Err(format!(
                    "the solver has no answer in time whether the result of `{name}` may be in the \
                     stack pointer, also with four times the limit"
                ));
            }
            // The accepted rules do not have this answer, so both sides would differ in it.
            Some(StackPointer::May) => {
                return Err(format!(
                    "the solver found out only the second time that the result of `{name}` may be \
                     in the stack pointer, and only --continue can use this answer"
                ));
            }
        }
    }
    // None of these is late any more, so this ends.
    check(cases, limit, rules)
}

/// The rules without an answer about the stack pointer, if the compiler would fail only because
/// of them. Otherwise, their answers do not matter.
fn late_rules(
    cases: &Arc<KnownCases>,
    rules: &[Marked],
    list: &WorkList,
) -> Result<BTreeSet<String>, (Reason, String)> {
    let waiting: BTreeMap<_, _> = waiting(cases, &selection(rules), list)?
        .into_iter()
        .collect();
    let entries = list.entries.iter().enumerate();
    let errors = entries.filter(|(_, entry)| entry.is_error());
    let late: Option<Vec<_>> = errors.map(|(index, _)| waiting.get(&index)).collect();
    Ok(late.into_iter().flatten().flatten().cloned().collect())
}

impl<'m> Optimization<'m> {
    /// Whether [`Self::try_start_rules`] has something to do. Until then, no agent can begin.
    pub fn has_start_rules_to_try(&self) -> Result<bool, String> {
        Ok(self.state()?.own.start_rules.go_on())
    }

    /// Removes the rules of the start without which the programs get better, as the text of this
    /// file says. At most `at_once` measurements run at the same time. Does nothing if the log
    /// says that this optimization does not want it, or has done it.
    ///
    /// Asks `is_stopped` before each measurement, and then returns false. Whatever stops it, it
    /// can go on after [`Self::resume`], and measures nothing again that is in the log. An error
    /// if something failed twice that is not about the rules: otherwise, rules would stay that
    /// nobody has tried.
    pub fn try_start_rules(
        &self,
        at_once: NonZero<usize>,
        is_stopped: impl Fn() -> bool + Sync,
    ) -> Result<bool, String> {
        loop {
            let (round, left) = {
                let mut state = self.going_on()?;
                let own = &state.own;
                if !own.start_rules.go_on() {
                    return Ok(true);
                }
                match own.start_rules.next(&own.list, &state.rules) {
                    Next::Try(left) => {
                        let rules = state.rules.marked();
                        let round = Round {
                            set: set_of(&rules),
                            rules,
                            version: state.rules.version(),
                            list: Arc::clone(&own.list),
                        };
                        (round, left)
                    }
                    Next::Remove(line, tried) => {
                        let tried = tried.clone();
                        let rules = state.rules.marked();
                        drop(state);
                        self.remove_start_rules(line, &tried, rules)?;
                        continue;
                    }
                    Next::End => {
                        self.log(&mut state, Happened::StartRulesTried)?;
                        return Ok(true);
                    }
                }
            };
            let try_one = |operation: &Operation| match is_stopped() {
                true => Err(NotTried::Stopped),
                false => self.try_without(&round, operation, &is_stopped),
            };
            // After an error, the other measurement still gets to its line in the log.
            match try_in_parallel(at_once, &left, try_one, |_| true) {
                Ok(_) => {}
                Err(NotTried::Stopped) => return Ok(false),
                Err(NotTried::Failed(why)) => return Err(why),
            }
        }
    }

    /// Nobody else can have changed the rules, which [`Self::commit`] makes sure of.
    fn remove_start_rules(
        &self,
        line: u64,
        tried: &TriedWithout,
        rules: Vec<Marked<'m>>,
    ) -> Result<(), String> {
        let limit = self.settings.stack_pointer_limit;
        let (_, list) = describe(&self.cases, limit, rules, &tried.rules)
            .map_err(|why| not_removed(&tried.entries[0], &why))?;
        let list = list.map_err(|why| why.join("; "))?;
        let mut state = self.going_on()?;
        let changed = self.commit(&mut state, line, ChangedBy::Tool);
        changed.map_err(|(_, why)| why)?;
        state.own.list = Arc::new(list);
        Ok(())
    }

    /// Writes one line about this operation.
    fn try_without(
        &self,
        round: &Round<'m>,
        operation: &Operation,
        is_stopped: impl Fn() -> bool,
    ) -> Result<(), NotTried> {
        let limit = self.settings.stack_pointer_limit;
        let described = describe(&self.cases, limit, round.rules.clone(), &operation.rules);
        let (after, list) = described.map_err(|why| not_tried(operation.name(), &why))?;
        let (uncovered, result) = match list {
            Ok(list) => {
                let uncovered = uncovered(&round.list, &list, operation);
                let which = Which::Without {
                    version: round.version,
                    operation: operation.place,
                };
                let measured =
                    self.measure_without(round, (&after, which), operation, is_stopped)?;
                (uncovered, WithoutRules::Measured(measured))
            }
            Err(why) => (vec![], WithoutRules::Needed(why)),
        };
        let tried = TriedWithout {
            version: round.version,
            entries: operation.entries.clone(),
            rules: operation.rules.clone(),
            uncovered,
            result,
        };
        let mut state = self.locked()?;
        self.log(&mut state, Happened::TriedWithout(Box::new(tried)))?;
        Ok(())
    }

    /// As for a submission, it is measured once more if the rules are not the reason for a
    /// failure, but not after a wrong result: that never gets lost.
    fn measure_without(
        &self,
        round: &Round<'m>,
        (after, which): (&RuleSet, Which),
        operation: &Operation,
        is_stopped: impl Fn() -> bool,
    ) -> Result<Measurement, NotTried> {
        let mut has_failed = false;
        loop {
            let old = (&round.set, round.version);
            let (why, failures) = match self.measure_change(old, (after, which), None)? {
                Tried::Later if is_stopped() => return Err(NotTried::Stopped),
                Tried::Later => {
                    thread::sleep(MEASURE_AGAIN);
                    continue;
                }
                Tried::Compared(compared, failed) => {
                    let new = compared.broken_functions.iter();
                    let new = new.map(|function| (function.name.clone(), function.why.clone()));
                    // Otherwise, nobody would notice that the same function is lost without the
                    // rules.
                    let of_accepted = || {
                        let why = stopped_function(failed)?;
                        Some(format!("with the accepted rules, {why}"))
                    };
                    match stopped_function(new).or_else(of_accepted) {
                        Some(why) if compared.wrong_results().is_empty() => (why, vec![]),
                        _ => return Ok(Measurement::Compared(compared)),
                    }
                }
                Tried::Failed(failed, failures) => (Failed::why(failed), failures),
            };
            let name = operation.name();
            self.compiler_failed(None, format!("without the rules of {name}: {why}"), None)?;
            let result = Measurement::ToolFailed { failures };
            if !result.wrong_results().is_empty() {
                return Ok(result);
            }
            // What the next try uses must not come from this one.
            for side in [which, Which::Accepted(round.version)] {
                if let Some(trials) = &self.trials {
                    trials.forget(side);
                }
            }
            if has_failed {
                return Err(not_tried(operation.name(), &why).into());
            }
            if is_stopped() {
                return Err(NotTried::Stopped);
            }
            has_failed = true;
        }
    }
}

impl Operation {
    fn name(&self) -> &str {
        &self.entries[0]
    }
}

fn not_tried(operation: &str, why: &str) -> String {
    let what = format!(
        "tried the rules without those of {operation}, so nobody knows whether the programs are \
         better without them"
    );
    failed_twice(&what, why)
}

fn not_removed(operation: &str, why: &str) -> String {
    let what = format!(
        "wanted to remove the rules of {operation}. The programs are better without them, but these \
         rules are still there"
    );
    failed_twice(&what, why)
}

/// For whoever started the optimization.
fn failed_twice(what: &str, why: &str) -> String {
    format!(
        "the tool failed twice when it {what}. No agent has begun. Use --continue to try it again, \
         or start a new optimization with --keep-start-rules, which keeps all rules of the start: \
         {why}"
    )
}

/// The entries of other operations that only these rules covered, for example with a `rewrite`.
fn uncovered(before: &WorkList, after: &WorkList, operation: &Operation) -> Vec<String> {
    let lost = pairs(before, after).filter(|(before, after): &(&Entry, &Entry)| {
        before.state == State::Covered
            && after.state != State::Covered
            && !operation.entries.contains(&after.name)
    });
    lost.map(|(_, after)| after.name.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        common::{LIMIT, model},
        hand_written::rule_file,
        proved::tests::late,
    };

    const ADD: &str = "select add\n  (add $a $b)\n  ADD rd=$dst ra=$a rb=$b";
    const LTS: &str = "select lts\n  (lts $a $b)\n  SLT rd=$dst ra=$a rb=$b";
    const ROTATE: &str = "rewrite rotl\n  (rotl $a $b)\n  \
                          (or (shl $a (and $b 31)) (shru $a (and (sub 0 $b) 31)))";
    const ROTATE_BY_0: &str = "rewrite rotl_by_0\n  (rotl $a 0)\n  (or $a 0)";
    const COMBINE: &str = "combine same\n  (lts (add $a $b) (add $a $b))\n  (lts $a $a)";

    #[test]
    fn says_how_many_removed_rules_do_not_fit() {
        let model = model("toymin");
        let removed = [("add", ADD), ("lts", LTS)].map(|(name, text)| Removed {
            rules: RuleSet::parse(model, text).unwrap().rules,
            shown: RemovedRules {
                operation: name.into(),
                rules: vec![name.into()],
                cycles_at_o2: Some(0.5),
                bytes_at_os: Some(0.5),
            },
        });
        let tries = Tries {
            removed: removed.into(),
            ..Tries::default()
        };
        let one = crate::shared::shown_length(&tries.removed[0].shown);
        let mut used = 0;
        let shown = tries.removed(|_| true, one, &mut used).unwrap();
        assert_eq!((shown.operations.len(), shown.left_out, used), (1, 1, one));
        let shown = tries.removed(|rule| rule.name == "lts", one, &mut 0);
        let shown = shown.unwrap();
        assert_eq!(
            (&*shown.operations[0].operation, shown.left_out),
            ("lts", 0)
        );
        assert!(tries.removed(|_| false, one, &mut 0).is_none());
    }

    /// Without `add_constant`, only this rule can move the stack pointer. The result of the first
    /// step is always safe, or never.
    #[test]
    fn a_late_answer_about_the_stack_pointer_is_asked_again() {
        let model = model("toymin");
        let cases = KnownCases::new(model);
        let text = std::fs::read_to_string(rule_file("toymin")).unwrap();
        let parts = RuleSet::split(model, &text).unwrap().into_iter();
        let all = parts.map(|(text, _)| Marked::new(model, &text, LIMIT).ok().expect(&text));
        let all: Vec<_> = all.collect();
        let describe = |first: &str, limit, removed: &[&str]| {
            let text = format!("select two\n  (add sp #c) -> sp\n{first}  ADDI rd=sp ra=sp imm=c");
            let rules = all.iter().cloned().chain([late(model, &text)]);
            let removed: Vec<_> = removed.iter().map(ToString::to_string).collect();
            super::describe(&cases, limit, rules.collect(), &removed).map(|(_, list)| list)
        };
        let same = "  ADDI rd=sp ra=sp imm=0\n";
        let too_high = "  ADDI rd=sp ra=sp imm=8\n  ADDI rd=sp ra=sp imm=-8\n";
        // Nobody needs the answer.
        assert!(describe(same, Duration::ZERO, &[]).unwrap().is_ok());
        let error = |limit| describe(same, limit, &["add_constant"]).err().unwrap();
        let no_answer = error(Duration::ZERO);
        assert!(no_answer.contains("no answer in time"), "{no_answer}");
        let found = error(LIMIT);
        assert!(found.contains("only --continue can use"), "{found}");
        // The rules are surely needed if the answer is no, or if something else is missing too.
        let why = describe(too_high, LIMIT, &["add_constant"]).unwrap();
        let why = why.err().unwrap().join("; ");
        assert!(why.contains("no rule covers adding"), "{why}");
        assert!(!why.contains("no answer"), "{why}");
        let both = describe(same, Duration::ZERO, &["add_constant", "sub"]);
        assert!(both.unwrap().is_err());
    }

    #[test]
    fn only_operations_that_llvm_can_replace_are_tried() {
        let model = model("toymin");
        let rules = [ADD, LTS, ROTATE, COMBINE, ROTATE_BY_0];
        let rules = rules.map(|text| Marked::new(model, text, LIMIT).ok().expect(text));
        let mut list = WorkList::new(model, &set_of(&selection(&rules))).unwrap();
        let of = |list: &WorkList| -> Vec<_> {
            let all = operations(list, &rules).into_iter();
            all.map(|one| (one.entries, one.rules)).collect()
        };
        let one = |entries: &[&str], rules: &[&str]| {
            let all = [entries, rules].map(|all| all.iter().map(ToString::to_string).collect());
            let [entries, rules]: [Vec<String>; 2] = all;
            (entries, rules)
        };
        // In the order of the list. Programs need `add`, and a `combine` rule covers nothing.
        let rotate = ["rotl", "rotl_by_0"];
        let lts = one(&["`lts`"], &["lts"]);
        assert_eq!(of(&list), [one(&["`rotl`"], &rotate), lts.clone()]);
        // Another entry about the same operation has the same rules, so they are tried once.
        let place = list.entries.iter().position(|entry| entry.name == "`rotl`");
        let mut other = list.entries[place.unwrap()].clone();
        other.name = "another".into();
        list.entries.push(other);
        assert_eq!(
            of(&list),
            [one(&["`rotl`", "another"], &rotate), lts.clone()]
        );
        // If programs need that one, the rules can be for it.
        list.entries.last_mut().unwrap().is_required = true;
        assert_eq!(of(&list), [lts]);
    }
}
