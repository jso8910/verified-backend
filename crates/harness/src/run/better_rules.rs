//! A later part of a finished run: it takes the better rules of a new search without an LLM
//! (Q607 and Q608). No agent works in it.
//!
//! The search is another finished run. A rule is only replaced if a new one has the same
//! pattern and the same condition, can be used everywhere where the old one can, and is better
//! everywhere there, in the order in which the compiler chooses. All other rules stay.
//!
//! Everything is checked and proved before the first line is written. Then the log gets
//! [`Event::BetterRules`] and [`Event::Changed`], and the run ends again like every run. A stop
//! before the second line changes nothing, and after it, only the files are missing.
use std::{iter, path::Path, sync::Arc};

use model::TargetModel;
use proofs::Versions;
use rules::{Action, Rule, RuleSet, cases::KnownCases, compiler::Sides};
use source_hash::Hash;

use super::{Run, is_never_used, warnings_of};
use crate::{
    answers::Answers,
    log::{BetterRule, BetterRules, Event, Line, Questions},
    optimization::{Against, Place, bytes_in, folder_in, lines_of, optimizations_of, read_run},
    origins::full_name,
    proved::{Better, Logged, Marked, NotAgain, rules_after, rules_of_run},
    review::{missing, objections, review},
    shared::{History, Settings, Shared, State, files_of, folder_of, may_replace, proofs_in},
    unused_name::with_unused_name,
    worthwhile::{Known, compare_all, shown_costs},
};

/// What [`Run::take_better_rules`] has done.
#[derive(Debug)]
pub struct TakenRules {
    /// As the log has it. `None` if the search has no better rule. Then the log stays as it is.
    pub better: Option<BetterRules>,
    /// Whether the run had them already, so that at most its files were missing.
    pub was_there: bool,
    /// The old rules that stay because nobody knows whether a new one is better, with the reason.
    pub not_compared: Vec<String>,
    /// What could not be written about contradictions of other rules.
    pub problems: Vec<String>,
}

impl<'m> Run<'m> {
    /// Replaces rules of the finished run `run` with better ones of the finished run `search`,
    /// as its part `part`. `finished` is the folder that [`Self::finish`] gets.
    ///
    /// If anything is against it, the error says so, and the log and the files stay as they are.
    /// Only contradictions that are in the log of an optimization already go where they belong,
    /// as at every start. This can be repeated whenever the program was killed.
    pub fn take_better_rules(
        model: &'m TargetModel<'m>,
        runs: &Path,
        (run, part): (&str, &str),
        search: &str,
        finished: &Path,
        settings: Settings,
        versions: &Versions,
    ) -> Result<TakenRules, String> {
        let isa = &model.machine.name;
        let folder = folder_of(runs, run)?;
        if folder_in(runs, run, part)?.exists() {
            return Err(format!("the run {run} has an optimization {part} already"));
        }
        let bytes = bytes_in(&folder)?;
        let lines = lines_of(&folder, &bytes)?;
        let place = Place {
            runs: runs.into(),
            finished: finished.into(),
            run: run.into(),
            name: part.into(),
        };
        if let Some((better, is_finished)) = taken_part(&lines, part) {
            if better.search != search {
                let other = &better.search;
                return Err(format!("{run}/{part} has the rules of the search {other}"));
            }
            if !is_finished {
                let again = Self::resume(model, runs, run, finished, settings)?;
                again.finish(finished, versions)?;
            }
            let problems = nothing_against(model, &place, &rules_of_run(model, &lines)?)?;
            return Ok(TakenRules {
                better: Some(better.clone()),
                was_there: true,
                not_compared: vec![],
                problems,
            });
        }
        // This also locks the log of the search until the end.
        let (_search_log, found) = match search == run {
            true => return Err("a run cannot take its own rules".into()),
            false => read_run(isa, &folder_of(runs, search)?, search)?,
        };
        only_a_search(&found, search)?;
        let (log_of_run, of_run) = read_run(isa, &folder, run)?;
        drop(log_of_run);
        let cases = KnownCases::new(model);
        let old = rules_after(model, &of_run)?;
        let new = rules_after(model, &found)?;
        let (replaced, not_compared) = choose(&cases, &old, &new)?;
        if replaced.is_empty() {
            return Ok(TakenRules {
                better: None,
                was_there: false,
                not_compared,
                problems: vec![],
            });
        }
        let is_chosen = |rule: &&Logged| replaced.iter().any(|one| one.taken_from == rule.name);
        let chosen: Vec<_> = new.iter().filter(is_chosen).cloned().collect();
        let mut all = rules_of_run(model, &of_run)?;
        all.extend(chosen.iter().cloned());
        // This can write into the log of the run, so it must not be open here.
        nothing_against(model, &place, &all)?;

        let (mut log, lines) = read_run(isa, &folder, run)?;
        if bytes_in(&folder)? != bytes {
            return Err(format!("the log of the run {run} has changed. Try again"));
        }
        let mut hash = Hash::default();
        hash.add(&bytes_in(&folder_of(runs, search)?)?);
        let mut better = BetterRules {
            part: part.into(),
            search: search.into(),
            search_log: hash.text(),
            proof_seconds: settings.proof_limit.as_secs_f64(),
            question_seconds: model.question_limit.as_secs_f64(),
            prover: ::search::Versions::current(),
            replaced: replaced.into_iter().map(|one| one.rule).collect(),
            never_used: vec![],
            questions: Questions::default(),
        };
        let mut answers = Answers::read(model, &lines);
        for (name, lines) in logs_of_others(runs, run)? {
            let read = answers.read_another(model, &lines);
            answers.extend(read.about(model, &name, &chosen)?);
        }
        let read = answers.read_another(model, &found);
        answers.extend(read.about(model, search, &chosen)?);
        let proved = Better::prove(&cases, &lines, &better, &mut answers, &settings);
        let (proved, questions) = proved.map_err(|why| refused(run, why))?;
        better.questions = questions;
        better.never_used = check_list(&cases, &old, &better, &proved, &settings)?;
        let mut history = History::default();
        for line in &lines {
            history.add(line.number, &line.event);
        }
        // Otherwise, the log would have the new rules, and nobody could write the files.
        let files = files_of(finished, isa, run);
        may_replace(&files, &history.written)?;

        let (rules, new_lines) = proved.commit(better.clone(), &mut log)?;
        for line in &new_lines {
            answers.add(model, line.number, &line.event);
        }
        let mut state = State::new(&cases, log, rules, answers)?;
        state.proofs = Some(proofs_in(&files, isa));
        let lines = lines.into_iter().chain(new_lines).collect();
        let later: Self = Shared::with(cases, run, folder, settings, state, lines);
        later.finish(finished, versions)?;
        // It has the lock of the log.
        drop(later);
        // An optimization can have found a contradiction since, and could not write it here.
        let problems = nothing_against(model, &place, &all)?;
        Ok(TakenRules {
            better: Some(better),
            was_there: false,
            not_compared,
            problems,
        })
    }
}

/// An optimization and a later part of a run must not have the same name, because both are in
/// origins. An error if the run has such a part.
pub(crate) fn is_no_part(lines: &[Line], (run, name): (&str, &str)) -> Result<(), String> {
    match taken_part(lines, name) {
        Some(_) => Err(format!("{run}/{name} is a later part of the run already")),
        None => Ok(()),
    }
}

/// The part with this name, if its rules are in the run, and whether the run has ended since.
fn taken_part<'l>(lines: &'l [Line], part: &str) -> Option<(&'l BetterRules, bool)> {
    lines.iter().enumerate().find_map(|(index, line)| {
        let Event::BetterRules(better) = &line.event else {
            return None;
        };
        let mut later = lines[index..].iter().map(|line| &line.event);
        let is_its = |event: &Event| matches!(event, Event::Changed(c) if c.call() == line.number);
        (better.part == part && later.any(is_its)).then(|| {
            let is_finished = later.any(|event| matches!(event, Event::Finished));
            (&**better, is_finished)
        })
    })
}

/// An error if agents or an earlier part have changed the rules of this run.
fn only_a_search(lines: &[Line], name: &str) -> Result<(), String> {
    let mut searched = vec![];
    for line in lines {
        match &line.event {
            Event::Searched(_) => searched.push(line.number),
            Event::Changed(change) if !searched.contains(&change.call()) => {
                return Err(format!(
                    "the run {name} has rules that are not from its search"
                ));
            }
            _ => {}
        }
    }
    match searched.is_empty() {
        true => Err(format!("the run {name} has no search")),
        false => Ok(()),
    }
}

/// What the prover said in the optimizations of this run.
fn logs_of_others(runs: &Path, run: &str) -> Result<Vec<(String, Vec<Line>)>, String> {
    let names = optimizations_of(runs, run)?.into_iter().map(|name| {
        let folder = folder_in(runs, run, &name)?;
        Ok((
            full_name(run, &name),
            lines_of(&folder, &bytes_in(&folder)?)?,
        ))
    });
    names.collect()
}

/// An error if any log of the run has a contradiction about one of these rules. Returns what was
/// not possible to write about others.
fn nothing_against(
    model: &TargetModel,
    place: &Place,
    rules: &[Logged],
) -> Result<Vec<String>, String> {
    let read = rules
        .iter()
        .map(|rule| Ok(one_rule(model, rule)?.without_names()));
    let read: Vec<_> = read.collect::<Result<_, String>>()?;
    let next = "repair or move this log, and then use this command again";
    let told = place.ask_others_then(model, &read, next);
    let told = told.map_err(|why: Against| {
        why.explain(&format!("nobody may use the rules of {}", place.run))
    })?;
    Ok(told.problems)
}

/// Q623 (b) and Q624 (a), until the designer decides them: the log of the run stays as it is,
/// also if the prover says that an old or a new rule is wrong.
fn refused(run: &str, why: NotAgain) -> String {
    let reason = match why {
        NotAgain::Unproved(reason) => reason,
        NotAgain::Wrong(all) => {
            let reasons: Vec<_> = all.into_iter().map(|why| why.reason).collect();
            format!("{}. The log does not say this yet", reasons.join("\n"))
        }
    };
    format!("the rules of the run {run} stay as they are, because {reason}")
}

/// An error if the work list is not complete with the new rules, or worse than before. Returns
/// the warnings about rules that are never used any more.
fn check_list(
    cases: &Arc<KnownCases>,
    old: &[Logged],
    better: &BetterRules,
    proved: &Better,
    settings: &Settings,
) -> Result<Vec<String>, String> {
    let model = cases.model;
    let marked = proved.rules().marked();
    let (after, reason) = review(cases, &marked).map_err(|(_, error)| error)?;
    let missing = missing(&after);
    if !missing.is_empty() {
        return Err(format!(
            "with the new rules, the work list would not be complete: {}",
            missing.join("; ")
        ));
    }
    // Those that stay have their marks already.
    let before = old.iter().map(|rule| {
        let mut known = marked.iter();
        if let Some(known) = known.find(|marked| marked.text() == rule.text) {
            return Ok(known.clone());
        }
        let marked = Marked::new(model, &rule.text, settings.stack_pointer_limit);
        marked.map_err(|why| format!("the old rule `{}`: {why}", rule.name))
    });
    let before = before.collect::<Result<Vec<_>, String>>()?;
    let (before, _) = review(cases, &before).map_err(|(_, error)| error)?;
    let worse = objections(&before, (&after, reason), |_| true);
    if !worse.is_empty() {
        let worse: Vec<_> = worse.into_iter().map(|(_, text)| text).collect();
        return Err(format!("with the new rules, {}", worse.join("; ")));
    }
    // Their numbers do not matter here.
    let unused = |list| {
        let mut warnings = warnings_of(list, |_| Some(0));
        warnings.retain(is_never_used);
        warnings
    };
    let (earlier, now) = (unused(&before), unused(&after));
    let is_old = |name: &str| earlier.iter().any(|warning| warning.rule.name == name);
    let is_new = |name: &str| better.replaced.iter().any(|one| one.new_name == name);
    let new = now.into_iter().filter(|warning| {
        let name = &*warning.rule.name;
        !is_old(name) || is_new(name)
    });
    Ok(new
        .map(|warning| format!("`{}`: {}", warning.rule.name, warning.text))
        .collect())
}

struct Chosen {
    rule: BetterRule,
    /// The name of the new rule in the search.
    taken_from: String,
}

fn one_rule(model: &TargetModel, rule: &Logged) -> Result<Rule, String> {
    let rules = RuleSet::parse(model, &rule.text)?.rules;
    let [rule] = <[Rule; 1]>::try_from(rules).map_err(|_| "expected one rule")?;
    Ok(rule)
}

/// A selection rule to compare.
struct Candidate<'l> {
    logged: &'l Logged,
    rule: Rule,
    /// See [`Rule::without_names`].
    same: Rule,
}

impl Candidate<'_> {
    /// Whether both have the same pattern and the same condition.
    fn is_for_the_same(&self, other: &Self) -> bool {
        let parts = |one: &Self| (one.same.into, one.same.condition.clone());
        self.same.pattern == other.same.pattern && parts(self) == parts(other)
    }
}

fn candidates<'l>(model: &TargetModel, all: &'l [Logged]) -> Result<Vec<Candidate<'l>>, String> {
    let all = all.iter().map(|logged| {
        let rule = one_rule(model, logged)?;
        let same = rule.without_names();
        Ok(Candidate { logged, rule, same })
    });
    let mut all = all.collect::<Result<Vec<_>, String>>()?;
    // A rewrite has no cost of its own.
    all.retain(|one| matches!(one.rule.action, Action::Select(_)));
    Ok(all)
}

/// The old rules that get a better new one (Q608), in their order. Also why others were not
/// compared.
fn choose(
    cases: &Arc<KnownCases>,
    old: &[Logged],
    new: &[Logged],
) -> Result<(Vec<Chosen>, Vec<String>), String> {
    let model = cases.model;
    let known = candidates(model, old)?;
    let mut found = candidates(model, new)?;
    found.retain(|new| !known.iter().any(|old| old.same == new.same));
    let (mut chosen, mut not_compared) = (Vec::<Chosen>::new(), vec![]);
    for old_rule in &known {
        // The search has the best ones first.
        for new_rule in found.iter().filter(|new| new.is_for_the_same(old_rule)) {
            let mut compare = |own: &Candidate, other: &Candidate| {
                let compared = beside(cases, &own.rule, &other.rule)?;
                if compared.is_none() {
                    not_compared.push(format!(
                        "the tool does not know all costs of `{}`, or of `{}` of the search",
                        old_rule.logged.name, new_rule.logged.name
                    ));
                }
                Ok::<_, String>(compared)
            };
            let Some(old_beside) = compare(old_rule, new_rule)? else {
                continue;
            };
            if !old_beside.is_worse {
                continue;
            }
            // Another rule of the run can be as good as the new one everywhere. Then the
            // compiler would not use the new one, and nothing gets better.
            let mut is_useless = false;
            for other in &known {
                let is_other = other.logged.name != old_rule.logged.name;
                if is_other && other.is_for_the_same(old_rule) {
                    let compared = compare(new_rule, other)?;
                    is_useless |= compared.is_none_or(|new| new.is_useless);
                }
            }
            if is_useless {
                continue;
            }
            let earlier = chosen
                .iter()
                .find(|one| one.taken_from == new_rule.logged.name);
            let (new_name, text) = match earlier {
                Some(one) => (one.rule.new_name.clone(), one.rule.new.clone()),
                None => with_unused_name(model, new_rule.rule.clone(), |name| {
                    let mut others = chosen.iter().map(|one| &one.rule.new_name);
                    old.iter().any(|rule| rule.name == name) || others.any(|other| other == name)
                })?,
            };
            chosen.push(Chosen {
                rule: BetterRule {
                    old_name: old_rule.logged.name.clone(),
                    old: old_rule.logged.text.clone(),
                    old_line: old_rule.logged.call,
                    new_name,
                    new: text,
                    costs: old_beside.costs,
                },
                taken_from: new_rule.logged.name.clone(),
            });
            break;
        }
    }
    Ok((chosen, not_compared))
}

/// How one rule is beside another one, wherever it can be used itself.
struct Beside {
    /// The other one can be used everywhere there, and is better everywhere. Not if there is no
    /// place at all.
    is_worse: bool,
    /// The same, but the other one can also be equally good.
    is_useless: bool,
    /// The costs, for people. Those of the other one come first.
    costs: String,
}

/// Compares `own` with `other`. `None` if nobody knows the costs for all constants.
fn beside(cases: &Arc<KnownCases>, own: &Rule, other: &Rule) -> Result<Option<Beside>, String> {
    // They can have the same name.
    let named = |name: &str, rule: &Rule| Rule {
        name: name.into(),
        ..rule.clone()
    };
    let set = RuleSet {
        rules: vec![named("own", own), named("other", other)],
    };
    let judge = |own: &Rule, known: Known| {
        let sides = known.ok()?;
        let is_known = !sides.iter().any(|side| side.is_estimate);
        let is_as_good = |side: &Sides| side.before.is_some() && side.before <= side.after;
        is_known.then(|| Beside {
            is_worse: !sides.is_empty() && sides.iter().all(Sides::is_dearer),
            is_useless: sides.iter().all(is_as_good),
            costs: shown_costs(own, sides.iter()),
        })
    };
    let compared = compare_all(cases, iter::once((&set, &set.rules[0])), judge);
    Ok(compared.map_err(|(_, error)| error)?.pop().flatten())
}
