//! The search at the start of a run: its result is saved, and its rules become rules of the
//! run before any agent starts.
//!
//! The order on the disk is what makes a stop at any place harmless:
//!
//! 1. The complete result, in a file beside the log. Nothing trusts it: its rules are
//!    proved like all others.
//! 2. [`Event::Searched`]. Its line is the number of the rules, like the line of the call for
//!    the rules of an agent. So the log shows where they come from.
//! 3. [`Event::SearchChecked`], with the rules that are left out, and the state of each entry
//!    with all others.
//! 4. [`Event::Changed`] with all others, also if there are none. After it, the search never
//!    changes the rules again.
use std::{
    collections::BTreeSet,
    fs,
    io::ErrorKind,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use model::TargetModel;
use proofs::Versions;
use rules::{
    Node, Rule, RuleSet,
    cases::KnownCases,
    operation::Operation,
    work_list::{Search, SearchState, State as EntryState, WorkList},
};
use search::{Found, Limits, Progress as Saying, try_in_parallel};
use source_hash::Hash;

use super::{LargerRules, Run, Selection};
use crate::{
    log::{Event, LeftOut, Proof, Questions, Reason, SearchChecked, Searched, milliseconds, word},
    proved::{
        Marked, NotAgain, NotChanged, NotProved, ProvedRule, contradiction_in_search, mark_found,
        prove, prove_found, unproved,
    },
    review::{objections, review},
    shared::{State, Step},
};

const FILE: &str = "search.json";

/// What the log says about the search.
#[derive(Default)]
pub(super) struct Progress {
    /// The last one, with its line.
    pub searched: Option<(u64, Searched)>,
    pub checked: Option<SearchChecked>,
    /// Its rules are in the run.
    is_done: bool,
}

impl Progress {
    pub fn add(&mut self, number: u64, event: &Event) {
        match event {
            Event::Searched(searched) => self.searched = Some((number, searched.clone())),
            Event::SearchChecked(checked) => self.checked = Some(checked.clone()),
            Event::Changed(change) => {
                let line = self.searched.as_ref().map(|(line, _)| *line);
                self.is_done |= line == Some(change.call());
            }
            _ => {}
        }
    }
}

/// A result that fits the work list of this run.
pub(super) struct Usable {
    pub found: Found,
    /// Of the saved file.
    hash: String,
    /// What it says at each entry of the work list, in the order of its entries. They are
    /// the same for all lists of an ISA, so this is calculated only once.
    searches: Vec<Option<Search>>,
}

impl Usable {
    /// `file` is the content of the saved file.
    fn new(
        model: &TargetModel,
        list: &WorkList,
        found: Found,
        file: &[u8],
    ) -> Result<Self, String> {
        let mut list = list.clone();
        found.add_to(model, &mut list)?;
        let searches = list.entries.into_iter().map(|entry| entry.search);
        let mut hash = Hash::default();
        hash.add(file);
        Ok(Self {
            found,
            hash: hash.text(),
            searches: searches.collect(),
        })
    }

    /// The saved result, if it is of this version and these limits, in seconds. A damaged file is no
    /// error, because the search can run again.
    fn read(
        model: &TargetModel,
        list: &WorkList,
        path: &Path,
        limits: (u64, u64),
    ) -> Result<Option<Self>, String> {
        let bytes = match fs::read(path) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            bytes => bytes.map_err(|error| format!("{}: {error}", path.display()))?,
        };
        let found = Found::read(&String::from_utf8_lossy(&bytes), &model.machine.name);
        let found = found.ok().flatten();
        let found = found.filter(|f| (f.limit_seconds, f.pattern_limit_seconds) == limits);
        Ok(found.and_then(|found| Self::new(model, list, found, &bytes).ok()))
    }
}

/// For the report of a run with agents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchSummary {
    /// The rules that a run can take.
    pub found: usize,
    /// Those of them that are not in the run.
    pub left_out: usize,
    /// Candidates about which the solver did not decide.
    pub undecided: usize,
    /// The entries that its rules covered, before any agent started.
    pub covered: BTreeSet<String>,
}

/// Rules that are proved, and those that are not, with what the log says about both.
struct Outcome<'m> {
    proved: Vec<ProvedRule<'m>>,
    left_out: Vec<LeftOut>,
    questions: Questions,
}

/// How to ask the two questions about a rule. Only a test has others than [`Marked::new`]
/// and [`prove`].
struct Proofs<M, P> {
    mark: M,
    prove: P,
}

impl<'m> Run<'m> {
    /// Searches for rules without an LLM, and adds the proved ones that the compiler can
    /// use together. `limit` is the time of the solver for each candidate. Does nothing if
    /// this has happened already, also before the run was continued.
    ///
    /// Nobody waits for the search or the proofs. But it must come before every other
    /// change of the rules.
    ///
    /// The error after a contradiction is that of [`Shared::contradiction`].
    ///
    /// [`Shared::contradiction`]: crate::shared::Shared::contradiction
    pub fn search(&self, limit: Duration) -> Result<(), String> {
        let searched = self.search_and_add(limit);
        searched.map_err(|reason| self.contradiction().unwrap_or(reason))
    }

    fn search_and_add(&self, limit: Duration) -> Result<(), String> {
        let searching = self.harness.searching.lock();
        let _searching = searching.map_err(|_| "the search crashed before")?;
        let list = {
            let state = self.state()?;
            if state.own.search.is_done {
                return Ok(());
            }
            self.is_early(&state)?;
            Arc::clone(&state.own.list)
        };
        let limits = Limits {
            candidate: limit,
            pattern: self.settings.pattern_limit,
        };
        let (line, usable) = self.found(&list, limits)?;
        let start = Instant::now();
        let mut texts: Vec<_> = usable.found.rules().collect();
        let larger = texts.len() - usable.found.rules_for_operations().count();
        let larger_left_out = match self.settings.larger_rules {
            LargerRules::UpTo(most) if larger > most => {
                return Err(format!(
                    "the search has found {larger} rules for larger patterns, and more than \
                     {most} are only taken if somebody chooses that. The run waits, and its \
                     result is saved. Continue it with the same limits, and with --larger-rules \
                     take or --larger-rules leave-out. Without them, required entries can stay \
                     open. On five ISAs, these were four: loading and storing a register near \
                     the stack pointer and near the frame pointer"
                ));
            }
            LargerRules::UpTo(_) | LargerRules::Take => 0,
            LargerRules::LeaveOut => larger,
        };
        // They come last.
        texts.truncate(texts.len() - larger_left_out);
        let proofs = Proofs {
            mark: |text: &str, limit| Marked::new(self.model, text, limit),
            prove,
        };
        let Outcome {
            proved,
            mut left_out,
            questions,
        } = self.prove_found(&texts, &proofs)?;
        let (proved, after) = together(&self.cases, &list, proved, &mut left_out)?;
        // Whoever makes a list after the change must find this. The proofs cannot change it.
        let _ = self.harness.searches.set(usable);
        let after = self.with_searches(after);
        self.reach(Step::SearchProved);

        let states = after.entries.iter();
        let states = states.map(|entry| (entry.name.clone(), word(&entry.state)));

        let mut state = self.state()?;
        self.is_early(&state)?;
        let checked = SearchChecked {
            left_out,
            larger_left_out,
            questions,
            proof_seconds: self.settings.proof_limit.as_secs_f64(),
            milliseconds: milliseconds(start.elapsed()),
            states: Some(states.collect()),
        };
        state.record(self.model, Event::SearchChecked(checked))?;
        let State {
            log, rules, own, ..
        } = &mut *state;
        let changed = rules.commit(rules.version(), line, &[], proved, log);
        changed.map_err(|why| match why {
            NotChanged::Refused(reason) => reason,
            NotChanged::Outdated => unreachable!("the state is locked"),
        })?;
        own.list = after.into();
        own.search.is_done = true;
        Ok(())
    }

    /// The run with only the search: does [`Self::search`] and [`Self::finish`]. An error if
    /// agents have worked on this run, because this would end it for good.
    pub fn finish_search(
        &self,
        limit: Duration,
        folder: &Path,
        versions: &Versions,
    ) -> Result<Vec<String>, String> {
        {
            let state = self.state()?;
            if !state.history.runner.is_empty() || !state.own.agents.is_empty() {
                return Err("this run has agents, so it is not one with only the search".into());
            }
        }
        self.search(limit)?;
        self.finish(folder, versions)
    }

    /// An error if the rules have changed already, or cannot change any more.
    fn is_early(&self, state: &State<Selection>) -> Result<(), String> {
        if let Some(why) = state.why_ended() {
            return Err(why);
        }
        match state.rules.version() {
            0 => Ok(()),
            _ => Err("the search must come before all other changes of the rules".into()),
        }
    }

    /// The result of the search, and the line of the log that says so. The search only runs
    /// if there is no saved result.
    fn found(&self, list: &WorkList, limits: Limits) -> Result<(u64, Usable), String> {
        let model = self.model;
        let path = self.folder.join(FILE);
        let seconds = (limits.candidate.as_secs(), limits.pattern.as_secs());
        let saved = Usable::read(model, list, &path, seconds)?;
        let is_saved = saved.is_some();
        let start = Instant::now();
        let usable = match saved {
            Some(usable) => usable,
            None => {
                let found = search::find(model, limits, &Saying::quiet());
                let found = found.map_err(|error| self.not_found(error))?;
                let text = found.save();
                let usable = Usable::new(model, list, found, text.as_bytes())?;
                write_file(&path, &text)?;
                usable
            }
        };
        let time = (!is_saved).then(|| milliseconds(start.elapsed()));
        let mut state = self.state()?;
        // The last line can be about another version, another limit or another file.
        if let Some((line, old)) = state.own.search.searched.as_ref().filter(|_| is_saved)
            && *old == Searched::new(&usable.found, &usable.hash, old.milliseconds)
        {
            return Ok((*line, usable));
        }
        let searched = Searched::new(&usable.found, &usable.hash, time);
        let line = state.record(model, Event::Searched(searched))?;
        Ok((line, usable))
    }

    /// Only a contradiction ends the run. After every other error, it can continue.
    fn not_found(&self, error: String) -> String {
        if !prover::is_contradiction(&error) {
            return error;
        }
        self.stop(vec![contradiction_in_search(&error)])
    }

    /// Proves the rules, several at the same time. The search has proved them before, so one
    /// that is wrong now is a contradiction, and ends the run.
    fn prove_found(
        &self,
        texts: &[&str],
        proofs: &Proofs<
            impl Fn(&str, Duration) -> Result<Marked<'m>, NotProved> + Sync,
            impl Fn(&Marked<'m>, Duration) -> (Result<ProvedRule<'m>, NotProved>, Proof) + Sync,
        >,
    ) -> Result<Outcome<'m>, String> {
        // Only if somebody changed the saved file. Nothing is asked about the second one: the
        // log has only the name with an answer, so that would look like one about the first.
        let mut names = BTreeSet::new();
        let mut has_new_name = |text: &str| {
            let rules = RuleSet::split(self.model, text).unwrap_or_default();
            rules.into_iter().all(|(_, rule)| names.insert(rule.name))
        };
        let new: Vec<_> = texts
            .iter()
            .map(|text| (*text, has_new_name(text)))
            .collect();
        let ask = |(text, has_new_name): &(&str, bool)| {
            let mut questions = Questions::default();
            let result = match has_new_name {
                true => self.prove_one(text, &mut questions, proofs)?,
                false => Err("another rule has the same name".into()),
            };
            Ok::<_, String>((result, questions))
        };
        // Every error here ends the run or the program.
        let results = try_in_parallel(self.settings.proofs_at_once, &new, ask, |_| true)?;
        let mut outcome = Outcome {
            proved: vec![],
            left_out: vec![],
            questions: Questions::default(),
        };
        for (text, (result, questions)) in texts.iter().zip(results) {
            outcome.questions.proofs.extend(questions.proofs);
            let answers = questions.stack_pointer;
            outcome.questions.stack_pointer.extend(answers);
            match result {
                Ok(rule) => outcome.proved.push(rule),
                Err(reason) => outcome.left_out.push(LeftOut {
                    rule: (*text).into(),
                    reason,
                }),
            }
        }
        Ok(outcome)
    }

    /// The inner error is why the rule is left out. The outer one ends the search. Both
    /// questions get more time if the first answer is late (Q274), and after an error of
    /// the tool (Q279).
    fn prove_one(
        &self,
        text: &str,
        questions: &mut Questions,
        Proofs { mark, prove }: &Proofs<
            impl Fn(&str, Duration) -> Result<Marked<'m>, NotProved>,
            impl Fn(&Marked<'m>, Duration) -> (Result<ProvedRule<'m>, NotProved>, Proof),
        >,
    ) -> Result<Result<ProvedRule<'m>, String>, String> {
        let rule = match RuleSet::split(self.model, text).as_deref() {
            Ok([rule]) => rule.clone(),
            Ok(rules) => return Ok(Err(format!("expected one rule, not {}", rules.len()))),
            Err(why) => return Ok(Err(format!("{why:?}"))),
        };
        let mark = |text: &str, limit| mark_found(limit, |limit| mark(text, limit));
        let marked = match self.mark_with(&rule, &mut questions.stack_pointer, mark)? {
            Ok(marked) => marked,
            Err(why) => return Ok(Err(why.to_string())),
        };
        let limit = self.settings.proof_limit;
        let prove = |_| Ok(prove_found(limit, |limit| prove(&marked, limit)));
        let mut results = self.prove_all(&[rule], &mut questions.proofs, prove)?;
        let result = results.pop().expect("there is one for each rule");
        let is_wrong = |why: &NotProved| matches!(why, NotProved::Wrong(_));
        match result {
            Err(why) if is_wrong(&why) => match unproved(&marked.rule().name, marked.text(), why) {
                NotAgain::Wrong(why) => Err(self.stop(why)),
                NotAgain::Unproved(reason) => Ok(Err(reason)),
            },
            result => Ok(result.map_err(|why| why.to_string())),
        }
    }

    /// The open optional entries that an agent gets because of the search: a rule was found
    /// but left out, one instruction or a sequence of two does the same only for certain
    /// numbers, the solver did not decide about some, or the time of the search was over. If
    /// only some candidates could not be compared, it gets none ("The search inside a run" in
    /// `docs/decisions.md`). Only this function has the choice. Empty before the search,
    /// and in a run without it.
    pub fn optional_for_agents(&self) -> Result<BTreeSet<String>, String> {
        let state = self.state()?;
        let (Some(usable), Some(checked)) =
            (self.harness.searches.get(), &state.own.search.checked)
        else {
            return Ok(BTreeSet::new());
        };
        // A larger pattern is no reason.
        let one_operation: BTreeSet<_> = usable.found.rules_for_operations().collect();
        let left_out = checked.left_out.iter().map(|left_out| &*left_out.rule);
        let left_out = left_out.filter(|rule| one_operation.contains(rule));
        // One that nobody can read is for no entry.
        let left_out = left_out.filter_map(|rule| RuleSet::parse(self.model, rule).ok());
        let left_out: Vec<_> = left_out.flat_map(|set| set.rules).collect();
        let is_related = |search: &Search| {
            let names = [
                &search.only_with_numbers,
                &search.undecided,
                &search.undecided_with_numbers,
            ];
            search.state == SearchState::NotSearched || names.iter().any(|names| !names.is_empty())
        };
        let entries = state.own.list.entries.iter().filter(|entry| {
            !entry.is_required
                && entry.state == EntryState::Open
                && (entry.search.as_ref().is_some_and(is_related)
                    || left_out.iter().any(|rule| entry.is_for(rule)))
        });
        Ok(entries.map(|entry| entry.name.clone()).collect())
    }

    /// What the search did for this run, or `None` if it has not changed the rules.
    pub fn search_summary(&self) -> Result<Option<SearchSummary>, String> {
        let state = self.state()?;
        let progress = &state.own.search;
        let (Some((_, searched)), Some(checked), true) =
            (&progress.searched, &progress.checked, progress.is_done)
        else {
            return Ok(None);
        };
        let states = checked.states.iter().flatten();
        let covered = states.filter(|(_, state)| **state == word(&EntryState::Covered));
        let all = searched.all();
        Ok(Some(SearchSummary {
            found: all.proved,
            left_out: checked.left_out.len() + checked.larger_left_out,
            undecided: all.undecided,
            covered: covered.map(|(name, _)| name.clone()).collect(),
        }))
    }

    /// Reads what the search says at each entry, if its rules are in the run. **Known gap:**
    /// if the saved file is missing, changed or of another version, the work list says
    /// `not_searched`.
    pub(super) fn restore_searches(&self) -> Result<(), String> {
        let mut state = self.locked()?;
        let progress = &state.own.search;
        if let Some((_, searched)) = progress.searched.as_ref().filter(|_| progress.is_done) {
            let path = self.folder.join(FILE);
            // An older log is of another version, so no saved result fits it.
            let pattern = searched.pattern_limit_seconds.unwrap_or_default();
            let limits = (searched.limit_seconds, pattern);
            let usable = Usable::read(self.model, &state.own.list, &path, limits)?;
            let is_same = |usable: &Usable| searched.file.as_ref() == Some(&usable.hash);
            if let Some(usable) = usable.filter(is_same) {
                let _ = self.harness.searches.set(usable);
                state.own.list = self.with_searches(WorkList::clone(&state.own.list)).into();
            }
        }
        Ok(())
    }

    /// Adds what the search says. Every new work list of the run goes through here.
    pub(super) fn with_searches(&self, mut list: WorkList) -> WorkList {
        if let Some(usable) = self.harness.searches.get() {
            for (entry, search) in list.entries.iter_mut().zip(&usable.searches) {
                entry.search.clone_from(search);
            }
        }
        list
    }
}

/// The rules that `vb generate` accepts together, and their work list. The others go to
/// `left_out`, with the reason.
fn together<'m>(
    cases: &Arc<KnownCases>,
    before: &WorkList,
    rules: Vec<ProvedRule<'m>>,
    left_out: &mut Vec<LeftOut>,
) -> Result<(Vec<ProvedRule<'m>>, WorkList), String> {
    // Which rules are tried first. Others can need a rule for copies.
    let mut order: Vec<_> = (0..rules.len()).collect();
    order.sort_by_key(|index| !is_copy(rules[*index].marked().rule()));
    // The compiler gets them in the order of the search.
    let sorted = |chosen: &[usize]| {
        let chosen: BTreeSet<_> = chosen.iter().copied().collect();
        chosen.into_iter().map(|index| &rules[index])
    };
    let try_with = |chosen: &[usize]| -> Result<Result<WorkList, String>, String> {
        let marked: Vec<Marked> = sorted(chosen).map(|rule| rule.marked().clone()).collect();
        let (after, reason) = match review(cases, &marked) {
            Err((Reason::RuleSet, error)) => return Ok(Err(error)),
            result => result.map_err(|(_, error)| error)?,
        };
        let reasons = objections(before, (&after, reason), |_| true);
        let texts: Vec<_> = reasons.into_iter().map(|(_, text)| text).collect();
        Ok(match texts.is_empty() {
            true => Ok(after),
            false => Err(texts.join("\n")),
        })
    };
    // The first ones, which are accepted together.
    let mut good = 0;
    loop {
        let mut why = match try_with(&order)? {
            Ok(after) => return Ok((sorted(&order).cloned().collect(), after)),
            Err(why) => why,
        };
        // The first `good` are accepted, and the first `bad` are not.
        let mut bad = order.len();
        while bad - good > 1 {
            let middle = good.midpoint(bad);
            match try_with(&order[..middle])? {
                Ok(_) => good = middle,
                Err(reason) => (bad, why) = (middle, reason),
            }
        }
        if bad == 0 {
            return Err(format!("the run is refused without any rule: {why}"));
        }
        let rule = rules[order.remove(bad - 1)].marked().text();
        left_out.push(LeftOut {
            rule: rule.into(),
            reason: why,
        });
        good = bad - 1;
    }
}

fn is_copy(rule: &Rule) -> bool {
    matches!(rule.pattern, Node::Operation(Operation::Copy, _))
}

/// Writes a file completely or not at all, and it is on the disk afterwards.
fn write_file(path: &Path, text: &str) -> Result<(), String> {
    let written = source_hash::files::replace(path, text);
    written.map_err(|error| format!("cannot write {}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use std::{num::NonZero, sync::Mutex};

    use rules::test::About;
    use search::PATTERN_LIMIT;

    use super::*;
    use crate::{
        Settings,
        common::{LIMIT, folder, model, versions},
        log::{Contradiction, Log},
        proved::tests::AtOnce,
        run::tests::{at, names, submit},
        saved::found,
    };

    const ADD: &str = "select add\n  (add $a $b)\n  ADD rd=$dst ra=$a rb=$b";

    #[test]
    fn only_a_fitting_file_replaces_a_search() {
        let model = model("toymin");
        let folder = folder("saved-search");
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join(FILE);
        let list = WorkList::new(model, &RuleSet { rules: vec![] }).unwrap();
        let limits = (LIMIT.as_secs(), PATTERN_LIMIT.as_secs());
        let is_usable = |text: &str| {
            write_file(&path, text).unwrap();
            let read = Usable::read(model, &list, &path, limits).unwrap();
            read.is_some()
        };
        assert!(Usable::read(model, &list, &path, limits).unwrap().is_none());
        let good = found(model, ADD);
        assert!(is_usable(&good.save()));
        assert!(!is_usable(&good.save()[..500]));
        let changed = |change: &dyn Fn(&mut Found)| {
            let mut found = good.clone();
            change(&mut found);
            is_usable(&found.save())
        };
        assert!(changed(&|_| {}));
        assert!(!changed(&|found| found.limit_seconds -= 1));
        assert!(!changed(&|found| found.pattern_limit_seconds -= 1));
        assert!(!changed(&|found| found.isa = "toyflags".into()));
        assert!(!changed(&|found| found.versions.tool.push('0')));
        assert!(!changed(&|found| found.versions.z3.push('0')));
        assert!(!changed(&|found| found.compared.clear()));
        // An older version of the file had fewer fields, and without them nobody knows what
        // was not tried.
        let older = |field: &str| {
            let mut found: serde_json::Value = serde_json::from_str(&good.save()).unwrap();
            found.as_object_mut().unwrap().remove(field).unwrap();
            is_usable(&found.to_string())
        };
        for field in [
            "cannot_run",
            "left_out",
            "never_applied",
            "not_searched",
            "not_compared",
            "larger",
            "unread",
        ] {
            assert!(!older(field), "{field}");
        }
        // A rule of another ISA.
        let foreign = good.save().replace("ra=$a rb=$b", "rs1=$a rs2=$b");
        assert_ne!(foreign, good.save());
        assert!(!is_usable(&foreign));
    }

    /// Q274: on a busy computer, a run must not lose a rule that another one has.
    #[test]
    fn a_slow_proof_of_a_found_rule_gets_more_time() {
        let model = model("toymin");
        let folder = folder("search-slow");
        let settings = Settings::new(Duration::from_secs(1));
        let run = Run::start(model, &folder, "run", settings).unwrap();
        for (enough, expected, is_proved) in [
            (1, vec![1], true),
            (2, vec![1, 2], true),
            (4, vec![1, 2, 4], true),
            (5, vec![1, 2, 4], false),
        ] {
            let limits = Mutex::new(vec![]);
            let proofs = Proofs {
                mark: |text: &str, limit| Marked::new(model, text, limit),
                prove: |marked: &Marked<'static>, limit: Duration| {
                    limits.lock().unwrap().push(limit.as_secs());
                    match limit.as_secs() >= enough {
                        true => prove(marked, LIMIT),
                        false => (Err(NotProved::Unknown("time".into())), Proof::default()),
                    }
                },
            };
            let outcome = run.prove_found(&[ADD], &proofs).unwrap();
            assert_eq!(limits.into_inner().unwrap(), expected);
            assert_eq!(outcome.proved.len(), usize::from(is_proved));
            let left_out = (!is_proved).then(|| LeftOut {
                rule: ADD.into(),
                reason: "unknown: time".into(),
            });
            assert_eq!(outcome.left_out, Vec::from_iter(left_out));
            // Only the last attempt.
            assert_eq!(outcome.questions.proofs.len(), 1);
        }
    }

    /// Q279: a rare crash must not change which rules a run gets, and one that always comes
    /// back must not stop the run.
    #[test]
    fn a_question_that_crashes_is_asked_again() {
        const SUB: &str = "select sub\n  (sub $a $b)\n  SUB rd=$dst ra=$a rb=$b";
        let model = model("toymin");
        let settings = Settings::new(LIMIT);
        let run = Run::start(model, &folder("search-crash"), "run", settings).unwrap();
        type Why = fn(String) -> NotProved;
        let cases = [
            (NotProved::Error as Why, 1, 2, None),
            (NotProved::Error, 2, 3, None),
            (NotProved::Error, 3, 3, Some("error: text")),
            // Another try cannot change this.
            (NotProved::Unsupported, 1, 1, Some("unsupported: text")),
        ];
        for (about, (why, failures, expected, left_out)) in [About::Rule, About::StackPointer]
            .into_iter()
            .flat_map(|about| cases.map(|case| (about, case)))
        {
            let tries = Mutex::new(0);
            // The answer of the tool to one of the two questions about `add`.
            let fails = |asked: About, text: &str| {
                if asked != about || text != ADD {
                    return None;
                }
                let mut tries = tries.lock().unwrap();
                *tries += 1;
                (*tries <= failures).then(|| why("text".into()))
            };
            let proofs = Proofs {
                mark: |text: &str, limit| match fails(About::StackPointer, text) {
                    Some(why) => Err(why),
                    None => Marked::new(model, text, limit),
                },
                prove: |marked: &Marked<'static>, limit: Duration| match fails(
                    About::Rule,
                    marked.text(),
                ) {
                    Some(why) => (Err(why), Proof::default()),
                    None => prove(marked, limit),
                },
            };
            let outcome = run.prove_found(&[ADD, SUB], &proofs).unwrap();
            assert_eq!(tries.into_inner().unwrap(), expected);
            let proved = outcome.proved.iter();
            let proved: Vec<_> = proved.map(|rule| &*rule.marked().rule().name).collect();
            let left_out: Vec<_> = Vec::from_iter(left_out)
                .into_iter()
                .map(|reason| LeftOut {
                    rule: ADD.into(),
                    reason: reason.into(),
                })
                .collect();
            let names: &[_] = match left_out.is_empty() {
                true => &["add", "sub"],
                false => &["sub"],
            };
            assert_eq!(proved, names);
            assert_eq!(outcome.left_out, left_out);
            // The run goes on.
            assert!(run.rules().is_ok());
        }
    }

    /// Q440: the start of a run includes the rules of the search.
    #[test]
    fn proves_few_found_rules_at_once() {
        let model = model("toymin");
        let texts = (0..12).map(|index| ADD.replacen("add", &format!("add{index}"), 1));
        let texts: Vec<_> = texts.collect();
        let texts: Vec<_> = texts.iter().map(String::as_str).collect();
        let mut settings = Settings::new(LIMIT);
        settings.proofs_at_once = NonZero::new(2).unwrap();
        let run = Run::start(model, &folder("search-at-once"), "run", settings).unwrap();
        let count = AtOnce::default();
        let proofs = Proofs {
            mark: |text: &str, limit| Marked::new(model, text, limit),
            prove: |marked: &Marked<'static>, limit| count.during(|| prove(marked, limit)),
        };
        let outcome = run.prove_found(&texts, &proofs).unwrap();
        assert_eq!(outcome.proved.len(), 12);
        assert!(count.highest() <= 2, "{}", count.highest());
    }

    /// Without an answer, the rule is still taken.
    #[test]
    fn a_late_answer_about_the_stack_pointer_gets_more_time() {
        // It writes its result twice, so there is something to ask.
        const TWICE: &str = "select twice\n  (add $a #c)\n  ADDI rd=$t rs1=$a imm=c\n  \
                             CADD rd=$t -> $dst rs1=r0";
        let model = model("toymixed");
        let mut settings = Settings::new(LIMIT);
        settings.stack_pointer_limit = Duration::from_secs(1);
        let run = Run::start(model, &folder("search-late-mark"), "run", settings).unwrap();
        for (enough, expected, is_late) in [
            (1, vec![1], false),
            (4, vec![1, 2, 4], false),
            (5, vec![1, 2, 4], true),
        ] {
            let limits = Mutex::new(vec![]);
            let proofs = Proofs {
                mark: |text: &str, limit: Duration| {
                    limits.lock().unwrap().push(limit.as_secs());
                    let limit = match limit.as_secs() >= enough {
                        true => LIMIT,
                        false => Duration::ZERO,
                    };
                    Marked::new(model, text, limit)
                },
                prove,
            };
            let outcome = run.prove_found(&[TWICE], &proofs).unwrap();
            assert_eq!(limits.into_inner().unwrap(), expected);
            assert_eq!(outcome.left_out, []);
            assert_eq!(outcome.proved[0].marked().is_late(), is_late);
            assert_eq!(outcome.questions.stack_pointer.len(), 1);
        }
    }

    /// The search looks at the run once more after its proofs.
    #[test]
    fn nothing_is_added_if_the_run_changed_during_the_proofs() {
        let model = model("toymin");
        for ends in [false, true] {
            let folder = folder(&format!("search-overtaken-{ends}"));
            let run = Run::start(model, &folder, "run", Settings::new(LIMIT)).unwrap();
            write_file(&run.folder.join(FILE), &found(model, ADD).save()).unwrap();
            run.assign("a", &["`sub`".into()]).unwrap();
            let rules = folder.join("rules");
            at(&run, Step::SearchProved, move |run| match ends {
                true => _ = run.finish(&rules, &versions(run.model())).unwrap(),
                false => _ = submit(run, "sub", "SUB").unwrap(),
            });
            let error = run.search(LIMIT).unwrap_err();
            let expected = match ends {
                true => run.state().unwrap().why_ended().unwrap(),
                false => "the search must come before all other changes of the rules".into(),
            };
            assert_eq!(error, expected);
            assert_eq!(names(&run), if ends { &[][..] } else { &["sub"] });
            let text = fs::read_to_string(run.folder.join("log.jsonl")).unwrap();
            assert!(!text.contains("search_checked"), "{text}");
        }
    }

    #[test]
    fn only_the_first_contradiction_counts() {
        let folder = folder("search-two-contradictions");
        let settings = Settings::new(LIMIT);
        let run = Run::start(model("toymin"), &folder, "run", settings.clone()).unwrap();
        for reason in ["first", "second"] {
            let why = Contradiction::new(About::Rule, ADD, reason.into());
            assert_eq!(run.stop(vec![why]), "first");
        }
        assert_eq!(run.rules().unwrap_err(), "first");
        let text = fs::read_to_string(run.folder.join("log.jsonl")).unwrap();
        assert!(!text.contains("\"second\""), "{text}");
        drop(run);
        let again = Run::resume(
            model("toymin"),
            &folder,
            "run",
            &folder.join("rules"),
            settings,
        );
        assert_eq!(again.err(), Some("first".into()));
    }

    /// No log has it then, so only the error can say that nobody may continue.
    #[test]
    fn a_contradiction_in_the_search_is_in_the_error_if_the_log_fails() {
        let model = model("toymin");
        for is_alone in [false, true] {
            let folder = folder(&format!("search-log-fails-{is_alone}"));
            let settings = Settings::new(LIMIT);
            let limits = Limits {
                candidate: LIMIT,
                pattern: settings.pattern_limit,
            };
            let run = Run::start(model, &folder, "run", settings).unwrap();
            write_file(&run.folder.join(FILE), &found(model, ADD).save()).unwrap();
            // The log has the result of the search already, so the proofs come next.
            let list = Arc::clone(&run.state().unwrap().own.list);
            run.found(&list, limits).unwrap();
            run.state().unwrap().log = Log::broken(&folder.join("elsewhere"));
            *run.contradicts.lock().unwrap() = Some((About::Rule, "add".into()));
            let error = match is_alone {
                true => run
                    .finish_search(LIMIT, &folder.join("rules"), &versions(model))
                    .unwrap_err(),
                false => run.search(LIMIT).unwrap_err(),
            };
            assert!(error.starts_with("SERIOUS MISTAKE"), "{error}");
            for part in ["the log does not say this", "Do not continue it"] {
                assert!(error.contains(part), "{part}\n{error}");
            }
            let log = fs::read_to_string(run.folder.join("log.jsonl")).unwrap();
            assert!(!log.contains("SERIOUS MISTAKE"), "{log}");
        }
    }

    /// In the search, and in the proofs after it.
    #[test]
    fn a_contradiction_in_the_search_ends_the_run() {
        let model = model("toymin");
        let settings = Settings::new(LIMIT);
        for about in [None, Some(About::Rule), Some(About::StackPointer)] {
            let folder = folder(&format!("search-contradiction-{about:?}"));
            let run = Run::start(model, &folder, "run", settings.clone()).unwrap();
            let error = match about {
                None => {
                    let error = "one is wrong, so the random tester or the prover has a mistake";
                    // Everything else can be tried again.
                    assert_eq!(run.not_found("no answer".into()), "no answer");
                    assert!(run.rules().is_ok());
                    run.not_found(error.into())
                }
                Some(about) => {
                    let file = run.folder.join(FILE);
                    write_file(&file, &found(model, ADD).save()).unwrap();
                    *run.contradicts.lock().unwrap() = Some((about, "add".into()));
                    run.search(LIMIT).unwrap_err()
                }
            };
            assert!(error.starts_with("SERIOUS MISTAKE"), "{error}");
            assert_eq!(run.rules().unwrap_err(), error);
            assert_eq!(
                run.finish(&folder.join("rules"), &versions(run.model()))
                    .unwrap_err(),
                error
            );
            drop(run);
            let again = Run::resume(
                model,
                &folder,
                "run",
                &folder.join("rules"),
                settings.clone(),
            );
            assert_eq!(again.err(), Some(error));
        }
    }
}
