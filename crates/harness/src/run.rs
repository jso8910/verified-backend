//! A run of the selection harness: its work list, who works on which entries, and how
//! agents change the rules. [`crate::shared`] has the rest.
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    slice,
    sync::{Arc, Mutex, OnceLock},
    time::Instant,
};

use model::TargetModel;
use proofs::Origin;
use rules::{
    Rule, RuleSet,
    cases::KnownCases,
    steps,
    work_list::{Section, State as EntryState, WorkList},
};
use serde_json::Value;

mod better_rules;
mod search;
mod search_report;
pub use better_rules::TakenRules;
pub(crate) use better_rules::is_no_part;
pub use search::SearchSummary;
use search::{Progress, Usable};

pub use crate::shared::{LargerRules, Settings};

use crate::{
    in_steps::{AllSteps, HIDDEN_STEPS, fact_list, hide_steps, proved_facts},
    log::{Contradiction, Event, Notes, Reason},
    optimization::mark_optimizations,
    origins::{LogOf, Source, no_source, source_of},
    proved::{
        Marked, NotChanged, NotProved, ProvedRule, Rules, View, nameless, preview, prove, set_of,
    },
    review::{differences, endless, follows_rewrites, missing, objections, review},
    shared::{Harness, Shared, Step, current, fitting, fitting_by},
    tools::{
        self, Answer, Attempt, Call, Changed, CheckArguments, EntryDetails, FactList, ForOthers,
        Overview, ProblemKind, ProvedFact, ReportProblemArguments, Reported, RuleId, RuleWarning,
        SharedWarning, Tool, WorkListArguments,
    },
};

/// A run of the selection harness.
pub type Run<'m> = Shared<'m, Selection>;

/// What the selection harness keeps beside its state.
#[derive(Default)]
pub struct Selection {
    /// Only one search at a time.
    searching: Mutex<()>,
    /// Set as soon as the search is complete. See [`Run::with_searches`].
    searches: OnceLock<Usable>,
    /// What [`mark_optimizations`] needs, with the folder of all runs first. Only a run that was
    /// opened again can have optimizations, and one that gets better rules.
    place: Option<(PathBuf, String, PathBuf)>,
}

/// The work list, and what the log says about its entries.
pub struct Entries {
    /// Belongs to the rules of the run.
    list: Arc<WorkList>,
    /// The entries of each agent.
    agents: BTreeMap<String, BTreeSet<String>>,
    /// Since which line an agent has each of its entries without a break.
    since: BTreeMap<String, BTreeMap<String, u64>>,
    /// By the line of the call.
    submissions: BTreeMap<u64, Submission>,
    /// The rules in each `check` that an agent called, by the line of the call. As soon as
    /// there is an answer, only those that were proved.
    checks: BTreeMap<u64, Check>,
    /// Who added rules, by the line that is the number of these rules.
    sources: BTreeMap<u64, Source>,
    /// The entry that an agent gave up, with the reason, by the line of the call.
    given_up: BTreeMap<u64, (String, String)>,
    /// See [`Event::NeededRules`].
    needed: Vec<RuleWarning>,
    search: Progress,
}

/// See [`Run::checked_rules`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CheckedRules {
    pub rules: Vec<String>,
    /// How many are not in the list, because it would be too long.
    pub left_out: usize,
}

impl CheckedRules {
    /// The list as an agent gets it. In JSON, a comment in a rule cannot end the block that
    /// it is in.
    pub fn shown(&self) -> String {
        Self::show(&self.rules)
    }

    fn show(rules: &[String]) -> String {
        serde_json::to_string_pretty(rules).expect("texts can be written as JSON")
    }
}

struct Check {
    agent: String,
    rules: Vec<(String, Rule)>,
    has_answer: bool,
}

struct Submission {
    agent: String,
    /// The line of the call.
    number: u64,
    rules: String,
    proofs: Option<String>,
    /// The steps of each rule that has some, as the tool writes them. Empty if nobody can
    /// read them.
    in_steps: BTreeMap<String, String>,
    /// The facts in them that were proved, whatever happened to the rules.
    facts: Vec<ProvedFact>,
    replaces: Vec<RuleId>,
    /// The submitted rules, each with the entries that it is for. Empty if nobody can read
    /// them.
    entries: BTreeMap<String, BTreeSet<String>>,
    answer: Option<Result<Value, String>>,
}

impl<'m> Harness<'m> for Selection {
    const TAKES_COMBINES: bool = false;
    type Own = Entries;

    fn own(cases: &Arc<KnownCases>, rules: &Rules) -> Result<Entries, String> {
        let (list, _) = review(cases, &rules.marked()).map_err(|(_, error)| error)?;
        // Another version of the tool can say something else than before, and so can a rule
        // without an answer about the stack pointer that had one before.
        if let Some(reason) = &list.refused {
            return Err(format!(
                "`vb generate` refuses the rules of this run: {reason}"
            ));
        }
        Ok(Entries {
            list: Arc::new(list),
            agents: BTreeMap::new(),
            since: BTreeMap::new(),
            submissions: BTreeMap::new(),
            checks: BTreeMap::new(),
            sources: BTreeMap::new(),
            given_up: BTreeMap::new(),
            needed: vec![],
            search: Progress::default(),
        })
    }

    fn add(own: &mut Entries, model: &TargetModel, number: u64, event: &Event) {
        own.add(model, number, event);
    }

    fn missing(own: &Entries) -> Vec<String> {
        missing(&own.list)
    }

    fn origin(&self, own: &Entries, rule: &View, run: &str) -> Result<Origin, String> {
        own.origin(rule.number, run)
    }

    fn tell_others(&self, model: &TargetModel, new: &[Contradiction]) -> Vec<String> {
        let place = self.place.as_ref();
        place.map_or(vec![], |(runs, run, finished)| {
            mark_optimizations(model, (runs, run), finished, new)
        })
    }

    fn tools(&self, _: &Entries, _: &str) -> Vec<Tool> {
        tools::SELECTION.to_vec()
    }

    fn answer(
        run: &Run<'m>,
        number: u64,
        agent: &str,
        call: Call,
        notes: &mut Notes,
    ) -> Result<Answer, String> {
        match call {
            Call::WorkList(arguments) => run.show(agent, arguments),
            Call::FindInstructions(arguments) => {
                let list = run.work_list()?;
                run.find(&arguments, &list.instructions)
            }
            Call::Check(arguments) => run.check_or_run(arguments, notes),
            Call::Compile(arguments) => run.compile(number, &arguments),
            Call::SubmitRule(arguments) => {
                let rules = run.read(&arguments.rules, notes).and_then(|rules| {
                    let none = "there is no rule in the submission";
                    if rules.is_empty() {
                        return Err((Reason::Format, none.into()));
                    }
                    let proofs = arguments.proofs.as_deref().unwrap_or_default();
                    let steps = run.read_steps(proofs, &rules, notes)?;
                    Ok((rules, steps))
                });
                let added = rules.map_err(|(reason, text)| {
                    notes.refused.insert(reason);
                    text
                })?;
                run.change(number, agent, &arguments.replaces, added, notes)
            }
            Call::RemoveRule(arguments) => {
                run.change(number, agent, &[arguments.rule], Default::default(), notes)
            }
            Call::ReportProblem(arguments) => run.report(number, agent, &arguments),
            other => Err(tools::unknown(tools::SELECTION, other.tool())),
        }
    }
}

impl<'m> Run<'m> {
    /// Starts a run that nobody has started before. The name becomes a folder.
    pub fn start(
        model: &'m TargetModel<'m>,
        folder: &Path,
        name: &str,
        settings: Settings,
    ) -> Result<Self, String> {
        Self::open_new(model, folder, name, settings)
    }

    /// Continues a run from its log, whenever it stopped. All of its rules are proved
    /// again: a run uses no stored proofs.
    ///
    /// `finished` is the folder that [`Self::finish`] and [`Self::write_unfinished`] get. If
    /// two answers about a rule contradict each other, the proofs there say so too (Q317).
    pub fn resume(
        model: &'m TargetModel<'m>,
        folder: &Path,
        name: &str,
        finished: &Path,
        settings: Settings,
    ) -> Result<Self, String> {
        let tell = |new: &[Contradiction]| mark_optimizations(model, (folder, name), finished, new);
        let (mut run, unanswered) =
            Self::open_again(model, folder, name, finished, settings, tell)?;
        run.harness.place = Some((folder.into(), name.into(), finished.into()));
        run.restore_searches()?;
        run.answer_rest(unanswered)?;
        Ok(run)
    }

    /// Gives an agent these entries, and takes away the ones that it had.
    pub fn assign(&self, agent: &str, entries: &[String]) -> Result<(), String> {
        let mut state = self.state()?;
        for name in entries {
            state.own.entry(name)?;
        }
        state.record(
            self.model,
            Event::Assigned {
                agent: agent.into(),
                entries: entries.to_vec(),
            },
        )?;
        Ok(())
    }

    pub fn work_list(&self) -> Result<Arc<WorkList>, String> {
        Ok(Arc::clone(&self.state()?.own.list))
    }

    /// The texts of the rules that these agents had proved with `check`, but that nobody has
    /// submitted, for the agent that replaces them (Q416.1). The newest ones come first, and
    /// each is there once. They do not count as proved: whoever submits one has it proved
    /// again.
    pub fn checked_rules(&self, agents: &[String]) -> Result<CheckedRules, String> {
        // The first agent of its entries replaces nobody.
        if agents.is_empty() {
            return Ok(CheckedRules::default());
        }
        let all = self.state()?.own.checked_rules(self.model, agents);
        let count = all.len();
        // The limit is for the list as it is shown, so it counts what is around each rule too.
        let length = |rules: &[String]| CheckedRules::show(rules).chars().count();
        let empty = length(&[]);
        let rules = fitting_by(
            all.into_iter(),
            self.settings.checked_characters.saturating_sub(empty),
            &mut 0,
            |rule| length(slice::from_ref(rule)) - empty,
        );
        Ok(CheckedRules {
            left_out: count - rules.len(),
            rules,
        })
    }

    /// The entries that agents gave up, with the reason. The rules may cover one now.
    pub fn given_up(&self) -> Result<Vec<(String, String)>, String> {
        let state = self.state()?;
        Ok(state.own.given_up.values().cloned().collect())
    }

    fn show(&self, agent: &str, arguments: WorkListArguments) -> Result<Answer, String> {
        let state = self.state()?;
        if arguments.facts {
            return Ok(Answer::Facts(self.facts(agent, &state.own)));
        }
        let entries = state.own.list.entries.iter();
        if let Some(name) = arguments.entry {
            let entry = state.own.entry(&name)?;
            let rules = state.rules.views().filter(|view| entry.is_for(view.rule));
            let submissions = state.own.submissions.values();
            let attempts = submissions.filter(|submission| submission.is_for(&name));
            let shown = attempts.map(|one| one.show(|rule| state.own.sees_steps(agent, one, rule)));
            let all: Vec<_> = shown.collect();
            let count = all.len();
            let mut attempts = fitting(all.into_iter().rev(), self.settings.shown_characters);
            attempts.reverse();
            return Ok(Answer::Entry(Box::new(EntryDetails {
                entry: entry.clone(),
                all_yours_are_covered: state.own.covers_all(agent),
                rules: rules.map(current).collect(),
                attempts_left_out: count - attempts.len(),
                attempts,
            })));
        }
        let entries = entries.filter(|entry| arguments.section.is_none_or(|s| s == entry.section));
        let (covered, missing): (Vec<_>, Vec<_>) =
            entries.partition(|entry| entry.state == EntryState::Covered);
        let yours = state.own.agents.get(agent);
        let mut warnings = warnings_of(&state.own.list, |name| state.rules.number_of(name));
        warnings.retain(|warning| !state.own.needed.contains(warning));
        Ok(Answer::WorkList(Overview {
            yours: yours.into_iter().flatten().cloned().collect(),
            all_yours_are_covered: state.own.covers_all(agent),
            covered: covered.len(),
            all: covered.len() + missing.len(),
            missing: missing.into_iter().cloned().collect(),
            warnings: SharedWarning::join(warnings),
        }))
    }

    /// The built-in facts, and those that this agent may see, the newest first.
    fn facts(&self, agent: &str, own: &Entries) -> FactList {
        let submissions = own.submissions.values().rev();
        let seen = submissions.flat_map(|one| {
            let facts = one.facts.iter();
            facts.filter(|fact| own.sees_steps(agent, one, &fact.rule))
        });
        fact_list(seen, self.settings.shown_characters)
    }

    /// Makes a change of the rules, if everything about it is right. Nobody waits for
    /// the proofs of others: they do not depend on the other rules. Everything that does
    /// is checked again if the rules have changed in the meantime.
    fn change(
        &self,
        call: u64,
        agent: &str,
        replaced: &[RuleId],
        added: (Vec<(String, Rule)>, AllSteps),
        notes: &mut Notes,
    ) -> Result<Answer, String> {
        let mut answer = self.try_change(call, agent, replaced, added, notes)?;
        // After a change, nothing may fail any more, so the answer has it already.
        if let Answer::Change(changed) = &mut answer
            && !changed.is_done
        {
            changed.all_yours_are_covered = self.locked()?.own.covers_all(agent);
        }
        Ok(answer)
    }

    fn try_change(
        &self,
        call: u64,
        agent: &str,
        replaced: &[RuleId],
        (added, steps): (Vec<(String, Rule)>, AllSteps),
        notes: &mut Notes,
    ) -> Result<Answer, String> {
        let refuse = |notes: &mut Notes, reasons: Vec<(Reason, String)>| {
            let (reasons, refused): (Vec<_>, _) = reasons.into_iter().unzip();
            notes.refused.extend(reasons);
            Ok(Answer::Change(Changed {
                refused,
                ..Changed::default()
            }))
        };
        let removed: Vec<_> = replaced.iter().map(|id| id.name.clone()).collect();
        let new: Vec<Rule> = added.iter().map(|(_, rule)| rule.clone()).collect();
        // The answers do not depend on the other rules, so they are asked for only once. The
        // work list and the proved rules must have the same marks.
        let mut marked: Option<Vec<Marked>> = None;
        let mut proved: Option<Vec<ProvedRule>> = None;
        // The time of one answer, also if another change makes it start again.
        let mut first_needed_check: Option<Instant> = None;
        loop {
            let (rules, before, own, needed) = {
                let state = self.locked()?;
                if let Some(why) = state.why_ended() {
                    return refuse(notes, vec![(Reason::Ended, why)]);
                }
                let own = state.own.agents.get(agent).cloned();
                let needed = state.own.needed.clone();
                (
                    state.rules.clone(),
                    Arc::clone(&state.own.list),
                    own,
                    needed,
                )
            };
            let own = own.unwrap_or_default();
            let is_own = |rule: &Rule| {
                let mut entries = before.entries.iter().filter(|entry| entry.is_for(rule));
                entries.any(|entry| own.contains(&entry.name))
            };
            // Known before any work, and in every refusal. What is wrong with `replaced`
            // decides whether the other rules are needed, so nobody can say that then.
            let taken = |rule: &Rule| {
                let mut views = rules.views();
                let old = views.find(|view| view.rule.name == rule.name)?;
                (!removed.contains(&rule.name)).then_some(old)
            };
            let names = new.iter().filter_map(|rule| {
                let old = taken(rule)?;
                let name = &rule.name;
                let text = match is_own(old.rule) {
                    true => format!(
                        "there is already a rule named `{name}`, with the number {}. If yours is \
                         better, name the old one in `replaces`. Otherwise, give yours another \
                         name",
                        old.number
                    ),
                    false => format!(
                        "there is already a rule named `{name}`, for entries of other agents. \
                         Give yours another name"
                    ),
                };
                Some((name, text))
            });
            let mut names: BTreeMap<&String, String> = names.collect();
            let mut named = BTreeSet::new();
            let changed = rules.views().filter(|view| {
                let is_old = |id: &RuleId| id.name == view.rule.name && id.number != view.number;
                replaced.iter().any(is_old)
            });
            let shown = fitting(
                changed.map(|view| view.text),
                self.settings.shown_characters,
            );
            let reasons = replaced.iter().filter_map(|id| {
                let Some(view) = rules.views().find(|view| view.rule.name == id.name) else {
                    let text = format!("there is no rule named `{}`", id.name);
                    return Some((Reason::NoSuchRule, &id.name, text));
                };
                if view.number != id.number {
                    let now = match shown.contains(&view.text) {
                        true => format!(":\n{}", view.text),
                        false => ". Its text would make this answer too long. `work_list` shows \
                                  it for its entry"
                            .into(),
                    };
                    let text = format!(
                        "the rule `{}` has changed. It has the number {} now{now}",
                        id.name, view.number
                    );
                    return Some((Reason::Outdated, &id.name, text));
                }
                let text = || format!("the rule `{}` is for none of your entries", id.name);
                (!is_own(view.rule)).then(|| (Reason::NotYours, &id.name, text()))
            });
            // Each name once. Otherwise, a short call could get a very long answer.
            let reasons = reasons.filter(|(_, name, _)| named.insert(*name));
            let reasons: Vec<_> = reasons.map(|(reason, _, text)| (reason, text)).collect();
            if !reasons.is_empty() {
                let names = names.into_values().map(|text| (Reason::Names, text));
                return refuse(notes, reasons.into_iter().chain(names).collect());
            }
            // The order is in "Costs before the proof" in docs/decisions.md.
            let marked = match &marked {
                Some(marked) => marked.clone(),
                None => {
                    // Before the solver hears about them. They can only refuse a rule: `prove`
                    // tries the same inputs again, so that no rule is proved without them.
                    let problems = self.test_all(&added, &mut notes.questions.proofs);
                    let problems = problems.inspect_err(|_| {
                        notes.refused.insert(Reason::ProofError);
                    })?;
                    if !problems.is_empty() {
                        return Ok(self.not_every_rule(
                            &added,
                            names.into_values().collect(),
                            "random inputs show that not every rule is right",
                            &problems.into_iter().map(Err).collect::<Vec<_>>(),
                            notes,
                        ));
                    }
                    // The work list needs the answers. "No answer in time" is one, too.
                    let results = self.mark_all(&added, &steps, &mut notes.questions);
                    let results = results.inspect_err(|_| {
                        notes.refused.insert(Reason::ProofError);
                    })?;
                    match results {
                        Ok(rules) => marked.insert(rules).clone(),
                        Err(problems) => {
                            return Ok(self.not_every_rule(
                                &added,
                                names.into_values().collect(),
                                "the tool cannot say whether every rule may move the stack pointer",
                                &problems.into_iter().map(Err).collect::<Vec<_>>(),
                                notes,
                            ));
                        }
                    }
                }
            };
            let number_of = |name: &str| rules.number_of(name);
            let try_with = |new| self.try_rules(&before, rules.marked(), &removed, new, number_of);
            let no_list = |notes: &mut Notes, (reason, error)| {
                notes.refused.insert(reason);
                format!("{error}. Nothing was changed")
            };
            let (after, objections) = match try_with(marked.clone()) {
                Ok((Some(after), objections)) => (after, objections),
                // Nobody knows what the rules would do together.
                Ok((None, reasons)) => {
                    let names = names.into_values().map(|text| (Reason::Names, text));
                    return refuse(notes, names.chain(reasons).collect());
                }
                // Then the names are what is known for sure.
                Err(_) if !names.is_empty() => {
                    let names = names.into_values().map(|text| (Reason::Names, text));
                    return refuse(notes, names.collect());
                }
                Err(error) => return Err(no_list(notes, error)),
            };
            let mut unneeded = vec![];
            let mut for_others = vec![];
            for (index, rule) in new.iter().enumerate().filter(|(_, rule)| !is_own(rule)) {
                let mut without = marked.clone();
                without.remove(index);
                match try_with(without) {
                    // Without it, nothing else is wrong.
                    Ok((_, reasons)) if reasons.iter().all(|one| objections.contains(one)) => {
                        unneeded.push((index, reasons));
                    }
                    Ok(_) => {}
                    // The submission is refused in any case.
                    Err(_) if !names.is_empty() || !objections.is_empty() => {}
                    Err(error) => return Err(no_list(notes, error)),
                }
                let filled = before.entries.iter().zip(&after.entries);
                let filled = filled.filter(|(before, after)| {
                    after.is_for(rule)
                        && before.state != EntryState::Covered
                        && after.state == EntryState::Covered
                });
                for_others.push(ForOthers {
                    rule: rule.name.clone(),
                    filled: filled.map(|(entry, _)| entry.name.clone()).collect(),
                });
            }
            // Which of them can go together, so that nothing is wrong any more. Two rules for
            // one operation can each look unneeded, although the rest needs one of them.
            let is_unneeded = |name: &String| unneeded.iter().any(|(at, _)| new[*at].name == *name);
            // Otherwise, a name or an objection stays, and nobody has to try.
            let can_be_right = names.keys().all(|name| is_unneeded(name))
                && (objections.is_empty()
                    || unneeded.iter().any(|(_, without)| *without != objections));
            let mut left_out = vec![];
            let mut still_wrong = objections.clone();
            if can_be_right {
                for (index, without) in &unneeded {
                    let reasons = match left_out.is_empty() {
                        true => without.clone(),
                        false => {
                            let kept = marked.iter().enumerate();
                            let kept = kept.filter(|(at, _)| at != index && !left_out.contains(at));
                            match try_with(kept.map(|(_, rule)| rule.clone()).collect()) {
                                Ok((_, reasons)) => reasons,
                                // Not certain, so the answer does not say it.
                                Err(_) => continue,
                            }
                        }
                    };
                    if reasons.iter().all(|reason| still_wrong.contains(reason)) {
                        left_out.push(*index);
                        still_wrong = reasons;
                    }
                }
            }
            let is_right_without = can_be_right && still_wrong.is_empty();
            // Says only what is certain (Q272).
            let mut not_yours = vec![];
            for (index, without) in &unneeded {
                if is_right_without && !left_out.contains(index) {
                    continue;
                }
                let name = &new[*index].name;
                let is_taken = names.remove(name).is_some();
                let what = match (is_taken, is_right_without) {
                    // Another name would not help.
                    (true, _) => {
                        notes.refused.insert(Reason::Names);
                        format!("there is already a rule named `{name}`, and yours")
                    }
                    (false, true) => format!("the rule `{name}`"),
                    (false, false) => format!("`{name}`"),
                };
                let without_it = if is_right_without {
                    ", and the rest of the submission does not need it. Leave it out"
                } else if !is_taken && *without == objections {
                    ". The submission is refused for the same reasons without it."
                } else {
                    // Some of the reasons are about this rule or its name.
                    "."
                };
                let text = format!("{what} is for none of your entries{without_it}");
                not_yours.push((Reason::NotYours, text));
            }
            let names = names.into_values().map(|text| (Reason::Names, text));
            let reasons: Vec<_> = names.chain(not_yours).chain(objections).collect();
            if !reasons.is_empty() {
                return refuse(notes, reasons);
            }
            self.reach(Step::Checked);
            // Comparing costs (unit 9 of phase A) belongs here, before the first proof.
            // "Costs before the proof" in docs/decisions.md says what waits.
            let ready = match &proved {
                Some(rules) => rules.clone(),
                None => {
                    let limit = self.settings.proof_limit;
                    let prove = |index: usize| Ok(prove(&marked[index], limit));
                    let results = self.prove_all(&added, &mut notes.questions.proofs, prove);
                    let results = results.inspect_err(|_| {
                        notes.refused.insert(Reason::ProofError);
                    })?;
                    if results.iter().any(Result::is_err) {
                        return Ok(self.not_every_rule(
                            &added,
                            vec![],
                            "not every rule is proved",
                            &results,
                            notes,
                        ));
                    }
                    let rules: Vec<_> = results.into_iter().flatten().collect();
                    proved.insert(rules).clone()
                }
            };
            let entries = differences(&before, &after);
            let old = warnings_of(&before, number_of);
            let is_new = |name: &str| new.iter().any(|rule| rule.name == name);
            let number_after = |name: &str| match is_new(name) {
                true => Some(call),
                false => number_of(name),
            };
            let warnings = warnings_of(&after, number_after);
            let all = preview(rules.marked(), &removed, marked.clone());
            let all = all.expect("these rules have a work list");
            // What `remove_rule` would say.
            let is_needed = |warning: &RuleWarning| {
                self.reach(Step::Needed);
                let name = slice::from_ref(&warning.rule.name);
                is_refused(&self.try_rules(&after, all.clone(), name, vec![], number_after))
            };
            // One check can take seconds, so each warning is checked only when it is new, and
            // without a check, it is shown. `remove_rule` asks again in any case.
            let mut has_time = || {
                let start = first_needed_check.get_or_insert_with(Instant::now);
                start.elapsed() < self.settings.needed_limit
            };
            let (needed_after, mut warnings): (Vec<_>, Vec<_>) =
                warnings
                    .into_iter()
                    .partition(|warning| match old.contains(warning) {
                        true => needed.contains(warning),
                        false => is_never_used(warning) && has_time() && is_needed(warning),
                    });
            warnings.retain(|warning| !old.contains(warning));
            // Everything that can crash is before the change.
            let answer = Answer::Change(Changed {
                is_done: true,
                refused: vec![],
                rules: self.results_of(
                    &added,
                    &notes.questions.proofs,
                    &ready.iter().cloned().map(Ok).collect::<Vec<_>>(),
                ),
                number: (!new.is_empty()).then_some(call),
                entries,
                all_yours_are_covered: covers(&after, &own),
                for_others,
                warnings,
            });
            let after = Arc::new(self.with_searches(after));
            self.reach(Step::Proved);
            let mut state = self.locked()?;
            // It can end during the proofs, and then its rules are written already.
            if let Some(why) = state.why_ended() {
                return refuse(notes, vec![(Reason::Ended, why)]);
            }
            self.reach(Step::Locked);
            // Before the change, because nothing may fail after it. If it does not happen,
            // these warnings are about rules that nobody sees, or still right.
            if needed_after != needed && state.rules.version() == rules.version() {
                let warnings = needed_after;
                state.record(self.model, Event::NeededRules { warnings })?;
            }
            match state.commit(self.model, rules.version(), call, &removed, ready) {
                Ok(()) => {
                    state.own.list = after;
                    return Ok(answer);
                }
                Err(NotChanged::Outdated) => {}
                Err(NotChanged::Refused(reason)) => return Err(reason),
            }
        }
    }

    /// The work list after a change, and all reasons against the change, as if every name were
    /// free. There is no list only if a rule is removed twice. An error is one of the tool, and
    /// says nothing about the rules. `number_of` knows the rules that are not new.
    fn try_rules(
        &self,
        before: &WorkList,
        rules: Vec<Marked<'m>>,
        removed: &[String],
        new: Vec<Marked<'m>>,
        number_of: impl Fn(&str) -> Option<u64>,
    ) -> Tried {
        let all = match preview(rules, removed, new.clone()) {
            Ok(all) => all,
            Err(text) => return Ok((None, vec![(Reason::Names, text)])),
        };
        let (mut after, reason) = review(&self.cases, &all)?;
        let new = set_of(&new).rules;
        let (mut reasons, undecided) = endless(&self.cases, &set_of(&all), &new, number_of)?;
        // The list does not look for circles itself, because that can take long.
        after.warnings.extend(match follows_rewrites(&new) {
            true => undecided,
            false => {
                let known = before.warnings.iter().filter(|warning| {
                    warning.is_about_cycles() && !removed.contains(&warning.rule)
                });
                known.cloned().collect()
            }
        });
        reasons.extend(objections(before, (&after, reason), |_| true));
        Ok((Some(after), reasons))
    }

    fn report(
        &self,
        number: u64,
        agent: &str,
        arguments: &ReportProblemArguments,
    ) -> Result<Answer, String> {
        let state = self.state()?;
        if let Some(name) = &arguments.entry {
            state.own.entry(name)?;
        }
        if arguments.kind.gives_up() {
            let entry = arguments.entry.as_ref();
            let entry = entry.ok_or("giving up needs the name of the entry")?;
            let own = state.own.agents.get(agent);
            if !own.is_some_and(|own| own.contains(entry)) {
                return Err(format!("{entry} is not one of your entries"));
            }
            let is_frame = state.own.entry(entry)?.section == Section::Frame;
            if arguments.kind == ProblemKind::TooManyValues && !is_frame {
                return Err(format!(
                    "{entry} is not in the section `frame`, and only rules for these entries have \
                     a limit for new values. Use the kind `giving_up` to give it up"
                ));
            }
        }
        Ok(Answer::Report(Reported { number }))
    }

    /// The answer to a submission that changes nothing because of these results. `names` says
    /// which names are taken, besides.
    fn not_every_rule(
        &self,
        added: &[(String, Rule)],
        names: Vec<String>,
        refused: &str,
        results: &[Result<ProvedRule, NotProved>],
        notes: &mut Notes,
    ) -> Answer {
        let problems = results.iter().filter_map(|result| result.as_ref().err());
        notes.refused.extend(problems.map(Reason::from));
        if !names.is_empty() {
            notes.refused.insert(Reason::Names);
        }
        Answer::Change(Changed {
            refused: [vec![refused.into()], names].concat(),
            rules: self.results_of(added, &notes.questions.proofs, results),
            ..Changed::default()
        })
    }
}

/// The warnings of a list, with the numbers of the rules.
fn warnings_of(list: &WorkList, number_of: impl Fn(&str) -> Option<u64>) -> Vec<RuleWarning> {
    let warnings = list.warnings.iter().map(|warning| RuleWarning {
        rule: RuleId {
            name: warning.rule.clone(),
            number: number_of(&warning.rule).expect("the list is about these rules"),
        },
        text: warning.text.clone(),
    });
    warnings.collect()
}

/// See [`Run::try_rules`].
type Tried = Result<(Option<WorkList>, Vec<(Reason, String)>), (Reason, String)>;

/// Whether a change is surely refused. Without an answer in time, nobody knows.
fn is_refused(tried: &Tried) -> bool {
    tried.as_ref().is_ok_and(|(_, reasons)| !reasons.is_empty())
}

/// Other warnings are about a rewrite that the tool could not follow to its end. They are true
/// whether or not an entry needs the rule.
fn is_never_used(warning: &RuleWarning) -> bool {
    warning.text.starts_with("it is never used")
}

/// Whether rules cover all of these entries, and there is one.
fn covers(list: &WorkList, own: &BTreeSet<String>) -> bool {
    let is_own = |entry: &&rules::work_list::Entry| own.contains(&entry.name);
    let mut entries = list.entries.iter().filter(is_own).peekable();
    entries.peek().is_some() && entries.all(|entry| entry.state == EntryState::Covered)
}

impl Entries {
    fn covers_all(&self, agent: &str) -> bool {
        let own = self.agents.get(agent);
        own.is_some_and(|own| covers(&self.list, own))
    }

    fn entry(&self, name: &str) -> Result<&rules::work_list::Entry, String> {
        let mut entries = self.list.entries.iter();
        let entry = entries.find(|entry| entry.name == name);
        entry.ok_or_else(|| {
            let quoted = format!("`{name}`");
            let hint = match self.list.entries.iter().any(|entry| entry.name == quoted) {
                true => format!("Its name is {quoted}, with the backticks"),
                false => "Copy the name from the list, with the backticks that are in it".into(),
            };
            format!("the work list has no entry named {name}. {hint}")
        })
    }

    /// See [`Run::checked_rules`]. The name of a rule makes no difference.
    fn checked_rules(&self, model: &TargetModel, agents: &[String]) -> Vec<String> {
        let submitted = self.submissions.values();
        let submitted = submitted.flat_map(|one| RuleSet::split(model, &one.rules));
        let submitted = submitted.flatten().map(|(_, rule)| nameless(&rule));
        // Those that need no place in the list.
        let mut known: Vec<Rule> = submitted.collect();
        let checks = self.checks.values().rev();
        let checks = checks.filter(|check| check.has_answer && agents.contains(&check.agent));
        let mut texts = vec![];
        for (text, rule) in checks.flat_map(|check| check.rules.iter().rev()) {
            let rule = nameless(rule);
            if !known.contains(&rule) {
                known.push(rule);
                texts.push(text.clone());
            }
        }
        texts
    }

    /// Who added a rule to the run with this name. The number of the rule is the line of the
    /// call, or of the search.
    fn origin(&self, number: u64, run: &str) -> Result<Origin, String> {
        let source = self.sources.get(&number);
        let source = source.ok_or_else(|| no_source(number, LogOf::Run))?;
        Ok(source.origin(run))
    }

    /// Whether an agent may see the steps of a submission for this rule: its own, and those
    /// from before it took over an entry that the rule is for ("Facts and the proof helper" in
    /// docs/decisions.md). Only this decides it.
    fn sees_steps(&self, agent: &str, submission: &Submission, rule: &str) -> bool {
        let since = self.since.get(agent);
        let is_older = |entry: &String| {
            let since = since.and_then(|all| all.get(entry));
            since.is_some_and(|since| submission.number < *since)
        };
        let entries = submission.entries.get(rule);
        submission.agent == agent || entries.is_some_and(|all| all.iter().any(is_older))
    }

    /// Remembers what follows from a line of the log. The breakdown of a run also follows
    /// submissions and entries that were given up, in `Reading::add` of the runner. Both must
    /// understand them in the same way.
    fn add(&mut self, model: &TargetModel, number: u64, event: &Event) {
        self.search.add(number, event);
        if let Some(source) = source_of(event, LogOf::Run) {
            self.sources.insert(number, source);
        }
        match event {
            Event::Assigned { agent, entries } => {
                let since = self.since.entry(agent.clone()).or_default();
                since.retain(|entry, _| entries.contains(entry));
                for entry in entries {
                    since.entry(entry.clone()).or_insert(number);
                }
                let entries = entries.iter().cloned().collect();
                self.agents.insert(agent.clone(), entries);
            }
            Event::Called { agent, call } => match call {
                Call::SubmitRule(arguments) => {
                    // The answer says what is wrong with rules that nobody can read.
                    let rules = RuleSet::split(model, &arguments.rules).unwrap_or_default();
                    let entries = rules.iter().map(|(_, rule)| {
                        let entries = self.list.entries.iter();
                        let entries = entries.filter(|entry| entry.is_for(rule));
                        let names = entries.map(|entry| entry.name.clone()).collect();
                        (rule.name.clone(), names)
                    });
                    let proofs = arguments.proofs.as_deref().unwrap_or_default();
                    let proofs = steps::proofs(model, proofs).unwrap_or_default();
                    let submission = Submission {
                        agent: agent.clone(),
                        number,
                        rules: arguments.rules.clone(),
                        proofs: arguments.proofs.clone(),
                        in_steps: proofs
                            .into_iter()
                            .map(|proof| (proof.rule.clone(), proof.text(model)))
                            .collect(),
                        facts: vec![],
                        replaces: arguments.replaces.clone(),
                        entries: entries.collect(),
                        answer: None,
                    };
                    self.submissions.insert(number, submission);
                }
                Call::Check(CheckArguments {
                    rules: Some(rules), ..
                }) => {
                    let check = Check {
                        agent: agent.clone(),
                        rules: RuleSet::split(model, rules).unwrap_or_default(),
                        has_answer: false,
                    };
                    self.checks.insert(number, check);
                }
                Call::ReportProblem(arguments) if arguments.kind.gives_up() => {
                    let entry = arguments.entry.clone().unwrap_or_default();
                    let why = match arguments.kind {
                        // The report of the run must say that it is because of this limit.
                        ProblemKind::TooManyValues => {
                            format!("too many new values at once: {}", arguments.text)
                        }
                        _ => arguments.text.clone(),
                    };
                    self.given_up.insert(number, (entry, why));
                }
                _ => {}
            },
            // What only the log says about proofs is not remembered, so that no tool can
            // show it by accident. Only which facts are proved is.
            Event::Answered {
                call,
                answer,
                questions,
                ..
            } => {
                if let Some(submission) = self.submissions.get_mut(call) {
                    submission.answer = Some(answer.clone());
                    let blocks = submission.proofs.as_deref().unwrap_or_default();
                    let blocks = steps::proofs(model, blocks).unwrap_or_default();
                    submission.facts = proved_facts(model, &blocks, &questions.proofs);
                }
                if let Some(check) = self.checks.get_mut(call) {
                    check.has_answer = true;
                    let answer = answer.as_ref().ok();
                    let proved = answer.map(proved_in).unwrap_or_default();
                    check.rules.retain(|(_, rule)| proved.contains(&*rule.name));
                }
                if answer.is_err() {
                    self.given_up.remove(call);
                }
            }
            Event::NeededRules { warnings } => self.needed.clone_from(warnings),
            _ => {}
        }
    }
}

/// The names of the rules that were proved, in the answer of a `check`. A name is there only
/// once, because [`RuleSet::split`] refuses the same name twice.
fn proved_in(answer: &Value) -> BTreeSet<&str> {
    let rules = answer.get("rules").and_then(Value::as_array);
    let rules = rules.into_iter().flatten();
    let proved = rules.filter(|rule| rule["is_proved"] == true);
    proved.filter_map(|rule| rule["name"].as_str()).collect()
}

impl Submission {
    fn is_for(&self, entry: &str) -> bool {
        self.entries.values().any(|names| names.contains(entry))
    }

    /// `sees_steps` is the answer of [`Entries::sees_steps`] for a rule.
    fn show(&self, sees_steps: impl Fn(&str) -> bool) -> Attempt {
        let (mut answer, mut error) = match self.answer.clone() {
            Some(Ok(answer)) => (Some(answer), None),
            Some(Err(error)) => (None, Some(error)),
            None => (None, None),
        };
        let mut proofs = self.proofs.clone();
        let (seen, hidden): (Vec<_>, Vec<_>) =
            self.in_steps.iter().partition(|(rule, _)| sees_steps(rule));
        let sees_all = self.entries.keys().all(|rule| sees_steps(rule));
        if !sees_all && proofs.is_some() {
            // An error can be about each block, and a block that nobody can read about each rule.
            if seen.is_empty() || !hidden.is_empty() {
                error = error.map(|_| HIDDEN_STEPS.into());
            }
            let hidden: BTreeSet<_> = hidden.into_iter().map(|(rule, _)| &**rule).collect();
            proofs = Some(match seen.is_empty() {
                true => HIDDEN_STEPS.into(),
                // Without comments, which can be about the other rules.
                false => {
                    let seen = seen.into_iter().map(|(_, steps)| steps.clone());
                    // A block can be for a rule that is not there. Its name is hidden too.
                    let hidden = hidden
                        .iter()
                        .filter(|rule| self.entries.contains_key(**rule));
                    let hidden = hidden.map(|rule| format!("; proof {rule}: {HIDDEN_STEPS}\n"));
                    seen.chain(hidden).collect()
                }
            });
            if let Some(rules) = answer.as_mut().and_then(|answer| answer.get_mut("rules")) {
                hide_steps(rules, &hidden);
            }
        }
        Attempt {
            rules: self.rules.clone(),
            replaces: self.replaces.clone(),
            proofs,
            answer,
            error,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicBool, Ordering},
        thread,
        time::Duration,
    };

    use rules::test::About;
    use serde_json::json;
    use toy_isas::rejected::with_unknown_guards;

    use super::*;
    use crate::{
        common::{LIMIT, folder, model, versions},
        log::{Log, Proof, RunnerEvent},
        shared::{HAS_ENDED, Running, files_of, proofs_in},
        times::time_in,
    };

    const RUN: &str = "run";

    /// Does something as soon as a call, or the end of the run, reaches this place.
    pub fn at<'m>(run: &Run<'m>, step: Step, act: impl FnOnce(&Run<'m>) + Send + 'm) {
        *run.hook.lock().unwrap() = Some((step, Box::new(act)));
    }

    fn crash_at(run: &Run, step: Step) {
        at(run, step, move |_| panic!("a crash for a test: {step:?}"));
    }

    pub fn submit(run: &Run, name: &str, form: &str) -> Result<Answer, String> {
        let rule = format!("select {name}\n  ({name} $a $b)\n  {form} rd=$dst ra=$a rb=$b");
        run.call_json("a", "submit_rule", &json!({ "rules": rule }))
    }

    pub fn names(run: &Run) -> Vec<String> {
        let state = run.state().unwrap();
        state
            .rules
            .views()
            .map(|view| view.rule.name.clone())
            .collect()
    }

    /// The calls in the log, and the answers of those that have one.
    fn answers(folder: &Path) -> Vec<Option<Result<Value, String>>> {
        let (_, lines) = Log::open(&folder.join(RUN)).unwrap();
        let mut answers = BTreeMap::new();
        for line in lines {
            match line.event {
                Event::Called { .. } => _ = answers.insert(line.number, None),
                Event::Answered { call, answer, .. } => {
                    assert!(matches!(answers.insert(call, Some(answer)), Some(None)));
                }
                _ => {}
            }
        }
        answers.into_values().collect()
    }

    /// Why the calls in the log were refused, in the order of the answers.
    fn reasons(folder: &Path) -> Vec<Vec<Reason>> {
        let (_, lines) = Log::open(&folder.join(RUN)).unwrap();
        let reasons = lines.into_iter().filter_map(|line| match line.event {
            Event::Answered { refused, .. } => Some(refused.into_iter().collect()),
            _ => None,
        });
        reasons.collect()
    }

    #[test]
    fn a_crash_adds_no_rule() {
        let model = model("toymin");
        for step in [Step::Called, Step::Checked, Step::Proved, Step::Locked] {
            let folder = folder(&format!("crash-{step:?}"));
            let settings = Settings::new(LIMIT);
            let run = Run::start(model, &folder, RUN, settings.clone()).unwrap();
            run.assign("a", &["`add`", "`sub`", "`xor`"].map(String::from))
                .unwrap();
            submit(&run, "add", "ADD").unwrap();

            crash_at(&run, step);
            let error = submit(&run, "sub", "SUB").unwrap_err();
            let is_locked = step == Step::Locked;
            let expected = match is_locked {
                true => "the run must be continued again",
                false => "the tool crashed. Nothing was changed",
            };
            assert!(error.contains(expected), "{step:?}: {error}");
            let next = submit(&run, "xor", "XOR");
            match is_locked {
                true => assert_eq!(next.unwrap_err(), error),
                false => {
                    assert!(matches!(next, Ok(Answer::Change(changed)) if changed.is_done));
                    assert_eq!(names(&run), ["add", "xor"]);
                }
            }
            drop(run);
            let before = answers(&folder);
            match is_locked {
                true => assert!(matches!(&before[..], [Some(Ok(_)), None]), "{before:?}"),
                false => assert_eq!(before[1], Some(Err(error))),
            }

            // Not after the run continues, either.
            let run = Run::resume(model, &folder, RUN, &folder.join("rules"), settings).unwrap();
            let expected = if is_locked {
                &["add"][..]
            } else {
                &["add", "xor"]
            };
            assert_eq!(names(&run), expected);
            submit(&run, "sub", "SUB").unwrap();
            assert_eq!(names(&run).len(), expected.len() + 1);
            drop(run);
            let after = answers(&folder);
            assert!(matches!(&after[1], Some(Err(error)) if error.contains("Nothing was changed")));
            assert!(after.iter().all(Option::is_some));
            let expected = match is_locked {
                true => [vec![], vec![Reason::Stopped], vec![]].to_vec(),
                false => [vec![], vec![Reason::ToolFailed], vec![], vec![]].to_vec(),
            };
            assert_eq!(reasons(&folder), expected);
        }
    }

    /// Its rules are in the folder of finished runs then, and do not change any more.
    #[test]
    fn a_run_that_ends_during_a_proof_gets_no_rule() {
        let model = model("toymin");
        for step in [Step::Called, Step::Checked, Step::Proved] {
            let folder = folder(&format!("ends-{step:?}"));
            let rules = folder.join("rules");
            let run = Run::start(model, &folder, RUN, Settings::new(LIMIT)).unwrap();
            run.assign("a", &["`add`", "`sub`"].map(String::from))
                .unwrap();
            submit(&run, "add", "ADD").unwrap();
            let end_in = rules.clone();
            at(&run, step, move |run| {
                _ = run.finish(&end_in, &versions(run.model())).unwrap()
            });
            let Ok(Answer::Change(late)) = submit(&run, "sub", "SUB") else {
                panic!("a refusal is no error");
            };
            assert!(!late.is_done && late.number.is_none(), "{step:?}: {late:?}");
            assert_eq!(late.refused, [HAS_ENDED]);
            assert_eq!(names(&run), ["add"]);
            let text = run.rules().unwrap();
            drop(run);

            assert_eq!(reasons(&folder), [vec![], vec![Reason::Ended]]);
            let run = Run::resume(
                model,
                &folder,
                RUN,
                &folder.join("rules"),
                Settings::new(LIMIT),
            )
            .unwrap();
            assert_eq!(names(&run), ["add"]);
            run.finish(&rules, &versions(run.model())).unwrap();
            let file = rules.join("toymin").join(RUN).join("toymin.rules");
            assert_eq!(fs::read_to_string(file).unwrap(), text);
        }
    }

    /// Then nobody can trust the prover, so nothing is added any more, not even what was
    /// proved at the same time.
    #[test]
    fn a_contradiction_stops_the_run() {
        let model = model("toymin");
        let questions = [About::Rule, About::StackPointer];
        let cases = ["submit_rule", "check"].map(|tool| questions.map(|about| (tool, about)));
        for (tool, about) in cases.into_iter().flatten() {
            let folder = folder(&format!("contradiction-{tool}-{about:?}"));
            let rules = folder.join("rules");
            let settings = Settings::new(LIMIT);
            let run = Run::start(model, &folder, RUN, settings.clone()).unwrap();
            run.assign("a", &["`add`", "`sub`", "`or`"].map(String::from))
                .unwrap();
            submit(&run, "add", "ADD").unwrap();
            *run.contradicts.lock().unwrap() = Some((about, "or".into()));
            let own = "select or\n  (or $a $b)\n  OR rd=$dst ra=$a rb=$b";
            let sub = "select sub\n  (sub $a $b)\n  SUB rd=$dst ra=$a rb=$b";
            let both = json!({ "rules": format!("{sub}\n{own}") });
            // It happens while another call is ready to change the rules.
            let (sender, stopped) = std::sync::mpsc::channel();
            at(&run, Step::Proved, move |run| {
                sender.send(run.call_json("a", tool, &both)).unwrap();
            });
            let Ok(Answer::Change(late)) = submit(&run, "sub", "SUB") else {
                panic!("a refusal is no error");
            };
            let error = stopped.recv().unwrap().unwrap_err();
            for part in [
                "SERIOUS MISTAKE",
                "`or`",
                "both answers",
                "tell the designer",
            ] {
                assert!(error.contains(part), "{error}");
            }
            assert_eq!(time_in(&error), None, "{error}");
            assert_eq!((late.is_done, late.refused), (false, vec![error.clone()]));
            // Nobody gets anything else from this run.
            assert_eq!(submit(&run, "sub", "SUB").unwrap_err(), error);
            assert_eq!(
                run.finish(&rules, &versions(run.model())).unwrap_err(),
                error
            );
            assert_eq!(run.rules().unwrap_err(), error);
            assert_eq!(run.record_runner(RunnerEvent::Unpaused).unwrap_err(), error);
            assert!(!rules.exists());
            drop(run);

            let refused: &[_] = match tool {
                "check" => &[],
                _ => &[Reason::ProofError],
            };
            assert_eq!(
                reasons(&folder),
                [vec![], refused.to_vec(), vec![Reason::Ended]]
            );
            let lines = Log::open(&folder.join(RUN)).unwrap().1;
            let changes = lines
                .iter()
                .filter(|l| matches!(l.event, Event::Changed(_)));
            assert_eq!(changes.count(), 1);
            let why: Vec<_> = lines
                .iter()
                .filter_map(|line| match &line.event {
                    Event::Contradicted(all) => Some(all),
                    _ => None,
                })
                .flatten()
                .map(|why| (&*why.reason, &*why.rule))
                .collect();
            assert_eq!(why, [(&*error, own)]);
            for _ in 0..2 {
                let again =
                    Run::resume(model, &folder, RUN, &folder.join("rules"), settings.clone());
                assert_eq!(again.err(), Some(error.clone()));
            }
        }
    }

    /// Q317. The run has written its files, and goes on. An agent then checks a rule again
    /// that is in them.
    #[test]
    fn a_contradiction_also_changes_the_files_of_the_run() {
        let model = model("toymin");
        for (about, answer) in [
            (About::Rule, "wrong contradicted"),
            (About::StackPointer, "proved bits not-sp contradicted"),
        ] {
            let folder = folder(&format!("contradiction-files-{about:?}"));
            let finished = folder.join("rules");
            let run = Run::start(model, &folder, RUN, Settings::new(LIMIT)).unwrap();
            run.assign("a", &["`add`", "`or`"].map(String::from))
                .unwrap();
            submit(&run, "add", "ADD").unwrap();
            submit(&run, "or", "OR").unwrap();
            run.write_unfinished(&finished, &versions(model)).unwrap();
            let file = proofs_in(&files_of(&finished, "toymin", RUN), "toymin");
            let before = fs::read_to_string(&file).unwrap();
            *run.contradicts.lock().unwrap() = Some((about, "or".into()));
            let rule = "select or\n  (or $a $b)\n  OR rd=$dst ra=$a rb=$b";
            let error = run.call_json("a", "check", &json!({ "rules": rule }));
            assert!(error.unwrap_err().contains("SERIOUS MISTAKE"));
            let lines = before.lines().map(|line| {
                let words: Vec<_> = line.split(' ').collect();
                match words[0] {
                    "or" => format!("or {} {answer} {}\n", words[1], words[words.len() - 1]),
                    _ => format!("{line}\n"),
                }
            });
            let expected: String = lines.collect();
            assert_ne!(expected, before);
            assert_eq!(fs::read_to_string(&file).unwrap(), expected);
        }
    }

    /// The opposite of the answers from when the run continued, or from its end. The log then
    /// names the line with these, also if the run has finished, and the file says it too.
    #[test]
    fn a_continued_or_finished_run_notices_the_opposite_answer() {
        let model = model("toymin");
        for is_finished in [false, true] {
            let folder = folder(&format!("opposite-{is_finished}"));
            let finished = folder.join("rules");
            let settings = Settings::new(LIMIT);
            let run = Run::start(model, &folder, RUN, settings.clone()).unwrap();
            run.assign("a", &["`add`".into()]).unwrap();
            submit(&run, "add", "ADD").unwrap();
            run.write_unfinished(&finished, &versions(model)).unwrap();
            drop(run);
            let run = Run::resume(model, &folder, RUN, &finished, settings).unwrap();
            if is_finished {
                run.finish(&finished, &versions(model)).unwrap();
            }
            let rules = RuleSet::split(model, &run.rules().unwrap()).unwrap();
            let wrong = |_| {
                let wrong = NotProved::Wrong("an example".into());
                Ok((Err(wrong), Proof::default()))
            };
            let error = run.prove_all(&rules, &mut vec![], wrong).err().unwrap();
            assert!(error.contains("`proved` before, and now `"), "{error}");
            assert_eq!(run.rules().unwrap_err(), error);
            drop(run);
            let mut lines = Log::open(&folder.join(RUN)).unwrap().1;
            let Some(Event::Contradicted(all)) = lines.pop().map(|line| line.event) else {
                panic!("the log does not have it");
            };
            let last = lines.into_iter().rfind(|line| match line.event {
                Event::ProvedAgain(_) => is_finished,
                Event::Continued { .. } => !is_finished,
                _ => false,
            });
            let [why] = &all[..] else { panic!("{all:?}") };
            assert_eq!(why.earlier.as_ref().unwrap().line, last.unwrap().number);
            let file = proofs_in(&files_of(&finished, "toymin", RUN), "toymin");
            let stored = fs::read_to_string(&file).unwrap();
            assert!(stored.contains(" wrong contradicted "), "{stored}");
        }
    }

    /// Only a submission and a search add rules. Any other line is a mistake in the log.
    #[test]
    fn no_other_line_is_the_origin_of_a_rule() {
        let folder = folder("origins");
        let run = Run::start(model("toymin"), &folder, RUN, Settings::new(LIMIT)).unwrap();
        run.assign("a", &["`add`".into()]).unwrap();
        submit(&run, "add", "ADD").unwrap();
        let state = run.state().unwrap();
        let number = state.rules.views().next().unwrap().number;
        let origin = |number| state.own.origin(number, RUN);
        assert_eq!(origin(number), Ok(Origin::Llm(RUN.into())));
        for other in [0, number - 1, number + 1] {
            let line = format!("line {} of the log neither", other + 1);
            assert!(origin(other).unwrap_err().starts_with(&line));
        }
    }

    /// What is written must be the rules that the run has at the end.
    #[test]
    fn a_change_while_the_run_ends_is_not_lost() {
        let folder = folder("changes-while-ending");
        let rules = folder.join("rules");
        let run = Run::start(model("toymin"), &folder, RUN, Settings::new(LIMIT)).unwrap();
        run.assign("a", &["`add`", "`sub`"].map(String::from))
            .unwrap();
        submit(&run, "add", "ADD").unwrap();
        at(&run, Step::ProvedAgain, |run| {
            let late = submit(run, "sub", "SUB");
            assert!(matches!(late, Ok(Answer::Change(changed)) if changed.is_done));
        });
        let error = run.finish(&rules, &versions(run.model())).unwrap_err();
        assert!(error.contains("the rules changed"), "{error}");
        assert!(!rules.exists());
        run.finish(&rules, &versions(run.model())).unwrap();
        let file = rules.join("toymin").join(RUN).join("toymin.rules");
        let written = fs::read_to_string(file).unwrap();
        assert_eq!(written, run.rules().unwrap());
        assert!(written.contains("select sub"), "{written}");
    }

    /// Each submission makes the whole list again, and a run that continues does too.
    #[test]
    fn a_run_asks_the_solver_only_what_is_new() {
        let model = model("toymin");
        let folder = folder("known-cases");
        let run = Run::start(model, &folder, RUN, Settings::new(LIMIT)).unwrap();
        run.assign("a", &["`add`", "`sub`"].map(String::from))
            .unwrap();
        let small = "select small\n  (add $a #c)\n  if c * 3 == 0x2370\n  \
                     ADDI rd=$dst ra=$a imm=c";
        let small = json!({ "rules": small });
        run.call_json("a", "submit_rule", &small).unwrap();
        let asked = run.cases.asked();
        assert!(asked > 0);
        assert_eq!(run.cases.answered(), asked);
        // The list of this submission has all questions about `small` again.
        submit(&run, "sub", "SUB").unwrap();
        assert_eq!(names(&run), ["small", "sub"]);
        assert_eq!(run.cases.asked(), asked);

        let list = json!(*run.work_list().unwrap());
        drop(run);
        let run = Run::resume(model, &folder, RUN, &folder, Settings::new(LIMIT)).unwrap();
        assert_eq!(json!(*run.work_list().unwrap()), list);
        assert_eq!(run.cases.answered(), run.cases.asked());
    }

    /// Neither the check of a rule nor the work list may then say that a rule is wrong, or
    /// accept it.
    #[test]
    fn a_question_about_the_target_without_an_answer_is_no_refusal() {
        let model = model("toymin");
        let folder = folder("unknown-target");
        let mut run = Run::start(model, &folder, RUN, Settings::new(LIMIT)).unwrap();
        run.assign("a", &["`add`", "`sub`", "`xor`"].map(String::from))
            .unwrap();
        submit(&run, "sub", "SUB").unwrap();
        assert_eq!(names(&run), ["sub"]);
        let before = run.work_list().unwrap();

        let target = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let (machine, abi) = Box::leak(Box::new(target));
        let mut unknown = TargetModel::derive(machine, abi).unwrap();
        let mut forms = unknown.syntax.forms.iter_mut();
        let form = forms.find(|form| form.form.name == "LW").unwrap();
        form.instruction = Box::leak(Box::new(with_unknown_guards(form.instruction)));
        run.change_model(Box::leak(Box::new(unknown)));

        let load = "select load\n  (load32 $a)\n  LW rd=$dst ra=$a imm=0";
        let load = run.call_json("a", "submit_rule", &json!({ "rules": load }));
        // This one does not use the instruction, but the work list has it.
        let add = submit(&run, "add", "ADD");
        for (answer, start) in [(load, "line 1: load: "), (add, "LW: ")] {
            let error = answer.unwrap_err();
            let expected =
                format!("the tool failed, which is not your mistake: {start}no derived value");
            assert!(error.starts_with(&expected), "{error}");
        }
        assert_eq!(names(&run), ["sub"]);
        let after = run.work_list().unwrap();
        let states = |list: &WorkList| Vec::from_iter(list.entries.iter().map(|entry| entry.state));
        assert_eq!(states(&before), states(&after));
        drop(run);
        let failed = vec![Reason::ToolFailed];
        assert_eq!(reasons(&folder), [vec![], failed.clone(), failed]);
    }

    /// Then a warning stays, as if nobody had checked it.
    #[test]
    fn without_an_answer_no_rule_is_called_needed() {
        let why = || (Reason::NoAnswer, "the time ran out".to_owned());
        assert!(!is_refused(&Err(why())));
        assert!(!is_refused(&Ok((None, vec![]))));
        assert!(is_refused(&Ok((None, vec![why()]))));
    }

    /// The proof helper does not exist yet, so nothing else makes such a proof.
    #[test]
    fn says_only_that_there_are_hidden_steps() {
        let proof = |hidden_steps: &[&str]| Proof {
            hidden_steps: hidden_steps.iter().map(|step| (*step).into()).collect(),
            ..Proof::default()
        };
        // The helper can also try steps that do not help.
        let proofs = [proof(&["SECRET"]), proof(&[]), proof(&["SECRET"])];
        let late = NotProved::Unknown("late".into());
        let folder = folder("hidden-steps");
        let run = Run::start(model("toymin"), &folder, RUN, Settings::new(LIMIT)).unwrap();
        let add = "select add\n  (add $a $b)\n  ADD rd=$dst ra=$a rb=$b";
        let add = Marked::new(model("toymin"), add, LIMIT).ok().unwrap();
        let proved = || prove(&add, LIMIT).0;
        let results = run.results_of(&[], &proofs, &[proved(), proved(), Err(late)]);
        let note = "proved, with additional steps that you cannot see";
        let notes: Vec<_> = results.iter().map(|result| result.note).collect();
        assert_eq!(notes, [Some(note), None, None]);
        assert!(!format!("{results:?}").contains("SECRET"));
    }

    #[test]
    fn an_agent_has_few_calls_at_once() {
        let folder = folder("calls-at-once");
        let run = Run::start(model("toymin"), &folder, RUN, Settings::new(LIMIT)).unwrap();
        let call = |agent| run.call_json(agent, "work_list", &json!({}));
        let mut running: Vec<_> = (0..4).map(|_| Running::begin(&run, "a").unwrap()).collect();
        let error = call("a").unwrap_err();
        assert!(error.contains("at most 4 can run at once"), "{error}");
        let text = fs::read_to_string(folder.join(RUN).join("log.jsonl")).unwrap();
        let limit = r#""refused":[],"limit":"calls_at_once"}"#;
        assert!(text.lines().last().unwrap().contains(limit), "{text}");
        call("b").unwrap();
        running.pop();
        // Each call ends before its answer comes, also one that fails.
        for _ in 0..5 {
            call("a").unwrap();
            let unknown = json!({ "entry": "unknown" });
            run.call_json("a", "work_list", &unknown).unwrap_err();
        }
    }

    /// An entry needs `plain`, and `general` hides it.
    const PLAIN: &str = "select plain\n  (load32 $a)\n  LW rd=$dst imm=0 ra=$a";
    const GENERAL: &str = "select general\n  (load32 (add $a #c))\n  LW rd=$dst imm=c ra=$a";
    const OTHERS: &str = "select add\n  (add $a $b)\n  ADD rd=$dst ra=$a rb=$b\n\
                          select constant\n  (value #c)\n  LUI rd=$high imm=zext(c >> 16, 16)\n  \
                          ORI rd=$dst ra=$high imm=c & 0xffff";

    fn start_with(name: &str, needed_limit: Duration) -> (PathBuf, Run<'static>) {
        let folder = folder(name);
        let mut settings = Settings::new(LIMIT);
        settings.needed_limit = needed_limit;
        let run = Run::start(model("toymin"), &folder, RUN, settings).unwrap();
        let list = run.work_list().unwrap();
        let all: Vec<_> = list.entries.iter().map(|e| e.name.clone()).collect();
        run.assign("a", &all).unwrap();
        (folder, run)
    }

    /// The names of the rules with a warning.
    fn warned(run: &Run, rules: &[&str]) -> Vec<String> {
        let rules = json!({ "rules": rules.join("\n") });
        match run.call_json("a", "submit_rule", &rules).unwrap() {
            Answer::Change(Changed {
                is_done: true,
                warnings,
                ..
            }) => warnings.into_iter().map(|one| one.rule.name).collect(),
            other => panic!("{other:?}"),
        }
    }

    /// Q590: another change makes the answer start again, but its time goes on.
    #[test]
    fn the_time_for_checks_of_warnings_is_for_an_answer() {
        let limit = Duration::from_millis(200);
        let (folder, run) = start_with("needed-again", limit);
        assert_eq!(warned(&run, &[PLAIN, OTHERS]), [""; 0]);
        at(&run, Step::Proved, move |run| {
            thread::sleep(limit);
            submit(run, "sub", "SUB").unwrap();
        });
        assert_eq!(warned(&run, &[GENERAL]), ["plain"]);
        // The first round found that an entry needs the rule, but its change did not happen.
        drop(run);
        let (_, lines) = Log::open(&folder.join(RUN)).unwrap();
        let mut needed = lines.iter().map(|line| &line.event);
        assert!(!needed.any(|event| matches!(event, Event::NeededRules { .. })));
    }

    /// The check must use the rules after the change.
    #[test]
    fn a_new_rule_that_an_entry_needs_gets_no_warning() {
        let (_, run) = start_with("needed-new", Duration::MAX);
        assert_eq!(warned(&run, &[PLAIN, OTHERS, GENERAL]), [""; 0]);
    }

    /// Only the warning that a rule is never used is wrong if an entry needs the rule.
    #[test]
    fn only_warnings_that_a_rule_is_never_used_are_checked() {
        let rule = |text: &str| RuleWarning {
            rule: RuleId {
                name: "a".into(),
                number: 1,
            },
            text: text.into(),
        };
        assert!(is_never_used(&rule(
            "it is never used: `b` is used instead"
        )));
        assert!(!is_never_used(&rule("the tool follows 20 rewrites")));
        assert!(!is_never_used(&rule("the tool gave up before it had")));
    }

    /// Without time, no check may start. Otherwise the limit saves nothing.
    #[test]
    fn without_time_no_check_of_a_warning_starts() {
        for (limit, checks) in [(Duration::ZERO, false), (Duration::MAX, true)] {
            let (_, run) = start_with("needed-none", limit);
            warned(&run, &[PLAIN, OTHERS]);
            let has_checked = Arc::new(AtomicBool::new(false));
            let seen = Arc::clone(&has_checked);
            at(&run, Step::Needed, move |_| {
                seen.store(true, Ordering::Relaxed)
            });
            assert_eq!(warned(&run, &[GENERAL]).is_empty(), checks);
            assert_eq!(has_checked.load(Ordering::Relaxed), checks);
        }
    }

    /// Also for a tool that changes nothing.
    #[test]
    fn every_crash_has_an_answer() {
        let model = model("toymin");
        let folder = folder("crash-list");
        let run = Run::start(model, &folder, RUN, Settings::new(LIMIT)).unwrap();
        crash_at(&run, Step::Called);
        let error = run.call_json("a", "work_list", &json!({})).unwrap_err();
        assert!(error.contains("the tool crashed"), "{error}");
        drop(run);
        assert_eq!(answers(&folder), [Some(Err(error))]);
        assert_eq!(reasons(&folder), [vec![]]);
    }
}
