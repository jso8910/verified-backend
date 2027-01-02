//! What the tool does with the rules of the start before the first agent begins (Q644). Rules
//! for an operation that LLVM can replace anyway can make the programs worse. So it tries the
//! rules without those of one such operation at a time, and measures all programs. They go if
//! both means get better and nothing fails. The largest gain goes first. Then it tries all
//! others again, until a round finds nothing.
//!
//! Nothing here knows which rules are bad, and no LLM is asked. What happens next follows only
//! from the lines of the log, so it does not matter where the program is killed.
use std::{collections::BTreeMap, num::NonZero, sync::Arc, thread};

use ::search::try_in_parallel;
use rules::{
    RuleSet,
    work_list::{State, WorkList},
};

use super::{ChangedBy, Happened, MEASURE_AGAIN, Optimization, Tried};
use crate::{
    accepting::{Case, Gain, No, decide},
    compiler::{Failed, Which, about_the_rules},
    log::{ComparedRules, Measurement, Reason, TriedWithout, WithoutRules},
    proved::{Marked, Rules, preview, set_of},
    review::{missing, review, selection},
};

/// What the log says about these tries.
#[derive(Default)]
pub struct Tries {
    /// Whether this optimization tries them at all.
    are_wanted: bool,
    have_ended: bool,
    /// Those with the accepted rules, by their line.
    done: BTreeMap<u64, TriedWithout>,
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

/// The rules without some others, and their work list, or why the compiler would fail for
/// something.
type Described = (RuleSet, Result<WorkList, Vec<String>>);

/// The accepted rules during one round.
struct Round<'m> {
    rules: Vec<Marked<'m>>,
    set: RuleSet,
    version: u64,
    list: Arc<WorkList>,
}

impl Tries {
    pub fn new(are_wanted: bool) -> Self {
        Self {
            are_wanted,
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
            Happened::StartRulesTried => self.have_ended = true,
            _ => {}
        }
    }

    /// The results so far were about other rules.
    pub fn rules_changed(&mut self) {
        self.done.clear();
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

/// The first library function that failed although the rules are not the reason, for example
/// because there was not enough memory. For a program, [`crate::measuring::Measurer`] finds
/// this itself.
fn stopped_function(compared: &ComparedRules) -> Option<String> {
    let mut functions = compared.broken_functions.iter();
    let stopped = functions.find(|function| about_the_rules(&function.why).is_none());
    stopped.map(|function| format!("{}: {}", function.name, function.why))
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
        let (_, list) = self
            .describe(rules, &tried.rules)
            .map_err(|why| not_tried(&tried.entries[0], &why))?;
        let list = list.map_err(|why| why.join("; "))?;
        let mut state = self.going_on()?;
        let changed = self.commit(&mut state, line, ChangedBy::Tool);
        changed.map_err(|(_, why)| why)?;
        state.own.list = Arc::new(list);
        Ok(())
    }

    /// An error if the solver has no answer, also the second time.
    fn describe(&self, rules: Vec<Marked<'m>>, removed: &[String]) -> Result<Described, String> {
        let cases = Arc::clone(&self.cases);
        let after = preview(rules, removed, vec![])?;
        let set = set_of(&after);
        let reviewed = review(&cases, &after).or_else(|(reason, why)| match reason {
            Reason::NoAnswer | Reason::ToolFailed => review(&cases, &after),
            _ => Err((reason, why)),
        });
        let list = match reviewed {
            Ok((list, _)) => list,
            Err((Reason::NoAnswer | Reason::ToolFailed, why)) => return Err(why),
            Err((_, why)) => return Ok((set, Err(vec![why]))),
        };
        let why: Vec<_> = missing(&list)
            .into_iter()
            .chain(list.refused.clone())
            .collect();
        match why.is_empty() {
            true => Ok((set, Ok(list))),
            false => Ok((set, Err(why))),
        }
    }

    /// Writes one line about this operation.
    fn try_without(
        &self,
        round: &Round<'m>,
        operation: &Operation,
        is_stopped: impl Fn() -> bool,
    ) -> Result<(), NotTried> {
        let described = self.describe(round.rules.clone(), &operation.rules);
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
                Tried::Compared(compared) => match stopped_function(&compared) {
                    Some(why) if compared.wrong_results().is_empty() => {
                        if let Some(trials) = &self.trials {
                            trials.forget(which);
                        }
                        (why, vec![])
                    }
                    _ => return Ok(Measurement::Compared(compared)),
                },
                Tried::Failed(failed, failures) => (Failed::why(failed), failures),
            };
            let name = operation.name();
            self.compiler_failed(None, format!("without the rules of {name}: {why}"), None)?;
            let result = Measurement::ToolFailed { failures };
            if !result.wrong_results().is_empty() {
                return Ok(result);
            }
            if has_failed {
                return Err(not_tried(operation.name(), &why).into());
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

/// For whoever started the optimization.
fn not_tried(operation: &str, why: &str) -> String {
    format!(
        "the tool failed twice when it tried the rules without those of {operation}, so nobody knows \
         whether the programs are better without them. No agent has begun. Use --continue to try \
         it again, or start a new optimization with --keep-start-rules, which keeps all rules of \
         the start: {why}"
    )
}

/// The entries of other operations that only these rules covered, for example with a `rewrite`.
fn uncovered(before: &WorkList, after: &WorkList, operation: &Operation) -> Vec<String> {
    let pairs = before.entries.iter().zip(&after.entries);
    let lost = pairs.filter(|(before, after)| {
        before.state == State::Covered
            && after.state != State::Covered
            && !operation.entries.contains(&after.name)
    });
    lost.map(|(_, after)| after.name.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::{LIMIT, model};

    const ADD: &str = "select add\n  (add $a $b)\n  ADD rd=$dst ra=$a rb=$b";
    const LTS: &str = "select lts\n  (lts $a $b)\n  SLT rd=$dst ra=$a rb=$b";
    const ROTATE: &str = "rewrite rotl\n  (rotl $a $b)\n  \
                          (or (shl $a (and $b 31)) (shru $a (and (sub 0 $b) 31)))";
    const ROTATE_BY_0: &str = "rewrite rotl_by_0\n  (rotl $a 0)\n  (or $a 0)";
    const COMBINE: &str = "combine same\n  (lts (add $a $b) (add $a $b))\n  (lts $a $a)";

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
