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
use std::{collections::HashMap, iter, path::Path, sync::Arc};

use model::TargetModel;
use proofs::Versions;
use rules::{Action, Rule, RuleSet, cases::KnownCases, compiler::Sides};
use source_hash::Hash;

use super::{Run, is_never_used, warnings_of};
use crate::{
    answers::Answers,
    log::{
        BetterRule, BetterRules, Contradiction, Event, Line, Log, Questions, SearchedAgain,
        complete,
    },
    optimization::{
        Against, Place, bytes_in, folder_in, lines_in, lines_of, optimizations_of, read_run,
        run_not_again, search_again::search_again,
    },
    origins::full_name,
    proved::{Better, Logged, Marked, NotAgain, Rules, rules_after, rules_of_run},
    review::{missing, objections, review},
    shared::{
        History, Settings, State, also, contradictions_in, files_of, folder_of, may_replace,
        proofs_in, reason_of,
    },
    unused_name::with_unused_name,
    worthwhile::{Known, all_cases, compare_all, shown_costs},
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
    /// `refused` is the name of a rule of the run that the prover refuses now. It is replaced too,
    /// by what [`search_again`] finds.
    ///
    /// If anything is against it, the error says so, and the run keeps its rules. If a rule of the
    /// run or a new one is wrong, by the prover or any log of the run, the log of the run and the
    /// files get the contradiction for good, as when a run continues (Q317 and Q624). If only a
    /// proof is missing, nothing changes. This can be repeated whenever the program was killed.
    pub fn take_better_rules(
        model: &'m TargetModel<'m>,
        runs: &Path,
        (run, part): (&str, &str),
        (search, refused): (&str, Option<&str>),
        finished: &Path,
        settings: Settings,
        versions: &Versions,
    ) -> Result<TakenRules, String> {
        let isa = &model.machine.name;
        let folder = folder_of(runs, run)?;
        if folder_in(runs, run, part)?.exists() {
            return Err(format!("the run {run} has an optimization {part} already"));
        }
        // Whoever opens the log removes an incomplete last line.
        let bytes = complete(&bytes_in(&folder)?).to_vec();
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
            let again = better.searched_again.as_ref();
            if let Some(refused) = refused
                && again.is_none_or(|again| again.old_name != refused)
            {
                return Err(format!(
                    "{run}/{part} has its rules already, and did not search again for `{refused}`"
                ));
            }
            if !is_finished {
                let again = Self::resume(model, runs, run, finished, settings)?;
                again.finish(finished, versions)?;
            }
            let all = rules_of_run(model, &lines)?;
            let problems = nothing_against(model, &place, &all, &FromSearch::new(better))?;
            // It can be about a rule that the run never had, such as one of another search.
            if let Some(reason) = reason_of(&contradictions_in(&lines)) {
                let what = format!("{run}/{part} has its rules already, but nobody may use them");
                return Err(also(format!("{what}, because {reason}"), problems));
            }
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
        let mut answers = Answers::read(model, &of_run);
        let searched_again = match refused {
            Some(name) => {
                let (names, lines) = ((run, part), (&of_run[..], &old[..]));
                search_again(model, names, lines, name, &answers, &settings)?
            }
            None => None,
        };
        let searched_again = searched_again.map(|replacement| replacement.again);
        let old = with_found(old, searched_again.as_ref());
        let (replaced, not_compared) = choose(&cases, &old, &new, &settings)?;
        // With the option, everything is proved even so: that says what is the matter.
        if replaced.is_empty() && refused.is_none() {
            return Ok(TakenRules {
                better: None,
                was_there: false,
                not_compared,
                problems: vec![],
            });
        }
        let is_chosen = |rule: &&Logged| replaced.iter().any(|one| one.taken_from == rule.name);
        let mut chosen: Vec<_> = new.iter().filter(is_chosen).cloned().collect();
        chosen.extend(old.found.iter().cloned());
        let mut all = rules_of_run(model, &of_run)?;
        all.extend(chosen.iter().cloned());
        // This can write into the log of the run, so it must not be open here.
        let from_search = FromSearch {
            search,
            rules: replaced.iter().map(|one| &*one.rule.new).collect(),
        };
        nothing_against(model, &place, &all, &from_search)?;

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
            searched_again,
            never_used: vec![],
            questions: Questions::default(),
        };
        // Every log of the run counts, and that of the search.
        let mut others = logs_of_others(runs, run)?;
        others.push((search.into(), found));
        let mut wrong = vec![];
        for (name, lines) in others {
            let read = answers.read_another(model, &lines);
            let read = read.about(model, &name, &chosen)?;
            wrong.extend(answers.contradictions(model, &read));
            answers.extend(read);
        }
        let from_search = FromSearch {
            search,
            rules: better.replaced.iter().map(|one| &*one.new).collect(),
        };
        let proved = match wrong.is_empty() {
            true => Better::prove(&cases, &lines, &better, &mut answers, &settings),
            false => Err(NotAgain::Wrong(wrong)),
        };
        let (proved, questions) = proved.map_err(|why| {
            let found = why.contradictions().to_vec();
            let why = run_not_again(model, &mut log, (runs, run), finished, why);
            let error = format!("the run {run} gets no new rules, because {why}");
            from_search.also(model, error, &found)
        })?;
        if let Some(name) = refused.filter(|_| better.searched_again.is_none()) {
            return Err(format!(
                "the rule `{name}` is proved again, so nothing has to be searched. Use the command \
                 without --search-again"
            ));
        }
        better.questions = questions;
        better.never_used = check_list(&cases, &old, &better, &proved.rules().marked(), &settings)?;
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
        let lines = lines.into_iter().chain(new_lines).collect();
        let later = Self::with_better_rules(cases, &place, settings, (log, rules, answers), lines)?;
        later.finish(finished, versions).map_err(|error| {
            let found = lines_in(&folder).map(|lines| contradictions_in(&lines));
            from_search.also(model, error, &found.unwrap_or_default())
        })?;
        // It has the lock of the log.
        drop(later);
        // An optimization can have found a contradiction since, and could not write it here.
        let all = rules_of_run(model, &lines_in(&folder)?)?;
        let problems = nothing_against(model, &place, &all, &from_search)?;
        Ok(TakenRules {
            better: Some(better),
            was_there: false,
            not_compared,
            problems,
        })
    }

    /// The run with its new rules, which its log has already. Like [`Self::resume`], it knows where
    /// its optimizations are: the last proofs can find a contradiction too.
    pub(crate) fn with_better_rules(
        cases: Arc<KnownCases<'m>>,
        place: &Place,
        settings: Settings,
        (log, rules, answers): (Log, Rules<'m>, Answers),
        lines: Vec<Line>,
    ) -> Result<Self, String> {
        let Place {
            runs,
            finished,
            run,
            ..
        } = place;
        let isa = &cases.model.machine.name;
        let mut state = State::new(&cases, log, rules, answers)?;
        state.proofs = Some(proofs_in(&files_of(finished, isa, run), isa));
        let folder = folder_of(runs, run)?;
        let mut later = Self::with(cases, run, folder, settings, state, lines);
        later.harness.place = Some((runs.clone(), run.clone(), finished.clone()));
        Ok(later)
    }
}

/// The new rules that are from the search, by their texts.
struct FromSearch<'s> {
    search: &'s str,
    rules: Vec<&'s str>,
}

impl<'s> FromSearch<'s> {
    fn new(better: &'s BetterRules) -> Self {
        Self {
            search: &better.search,
            rules: better.replaced.iter().map(|one| &*one.new).collect(),
        }
    }

    /// Only the log of the run gets a contradiction (Q624). So if one is about a rule of the search,
    /// the error says what nobody can see there.
    fn also(&self, model: &TargetModel, error: String, found: &[Contradiction]) -> String {
        let same = |text: &str| {
            let rules = RuleSet::parse(model, text).map(|set| set.rules).ok()?;
            Some(rules.iter().map(Rule::without_names).collect::<Vec<_>>())
        };
        // They were read before, so each one is there.
        let rules: Vec<_> = self.rules.iter().map(|text| same(text)).collect();
        let is_from_here = |why: &Contradiction| rules.contains(&same(&why.rule));
        let search = self.search;
        let problem = found.iter().any(is_from_here).then(|| {
            format!(
                "the run {search} has such a rule too, so nobody may use {search} and its files \
                 either. Its log and its files do not say this"
            )
        });
        also(error, problem)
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
        let lines = lines_in(&folder_in(runs, run, &name)?)?;
        Ok((full_name(run, &name), lines))
    });
    names.collect()
}

/// An error if any log of the run has a contradiction about one of these rules. Returns what was
/// not possible to write about others.
fn nothing_against(
    model: &TargetModel,
    place: &Place,
    rules: &[Logged],
    from_search: &FromSearch,
) -> Result<Vec<String>, String> {
    let read = rules
        .iter()
        .map(|rule| Ok(one_rule(model, rule)?.without_names()));
    let read: Vec<_> = read.collect::<Result<_, String>>()?;
    let next = "repair or move this log, and then use this command again";
    let told = place.ask_others_then(model, &read, next);
    let told = told.map_err(|why: Against| {
        let found = why.found.clone();
        let error = why.explain(&format!("nobody may use the rules of {}", place.run));
        from_search.also(model, error, &found)
    })?;
    Ok(told.problems)
}

/// The rules of the run before the better ones.
struct OldRules {
    /// In their order, without the refused one.
    rules: Vec<Logged>,
    /// What the search has found instead of that one.
    found: Option<Logged>,
    /// That one. Only its name and its text count: no new rule may have them.
    refused: Option<Logged>,
}

impl OldRules {
    fn all(&self) -> impl Iterator<Item = &Logged> {
        self.rules.iter().chain(&self.found)
    }
}

fn with_found(mut rules: Vec<Logged>, again: Option<&SearchedAgain>) -> OldRules {
    let index = again.and_then(|again| rules.iter().position(|rule| rule.name == again.old_name));
    let refused = index.map(|index| rules.remove(index));
    let found = again.zip(refused.as_ref()).map(|(again, refused)| Logged {
        name: again.new_name.clone(),
        text: again.new.clone(),
        // The search proves without steps.
        steps: None,
        ..refused.clone()
    });
    OldRules {
        rules,
        found,
        refused,
    }
}

/// An error if the work list is not complete with the new rules, or worse than before. Returns
/// the warnings about rules that are never used any more.
fn check_list(
    cases: &Arc<KnownCases>,
    old: &OldRules,
    better: &BetterRules,
    marked: &[Marked],
    settings: &Settings,
) -> Result<Vec<String>, String> {
    let model = cases.model;
    let (after, reason) = review(cases, marked).map_err(|(_, error)| error)?;
    let missing = missing(&after);
    if !missing.is_empty() {
        return Err(format!(
            "with the new rules, the work list would not be complete: {}",
            missing.join("; ")
        ));
    }
    // Those that stay have their marks already. What only the refused rule could do does not count:
    // it was wrong.
    let before = old.all().map(|rule| {
        let mut known = marked.iter();
        if let Some(known) = known.find(|marked| marked.text() == rule.text) {
            return Ok(known.clone());
        }
        mark(model, rule, settings)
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
    let again = better.searched_again.as_ref();
    let is_new = |name: &str| {
        again.is_some_and(|again| again.new_name == name)
            || better.replaced.iter().any(|one| one.new_name == name)
    };
    let new = now.into_iter().filter(|warning| {
        let name = &*warning.rule.name;
        !is_old(name) || is_new(name)
    });
    Ok(new
        .map(|warning| format!("`{}`: {}", warning.rule.name, warning.text))
        .collect())
}

/// The mark is an answer of the solver, or says that there was none in time.
fn mark<'m>(
    model: &'m TargetModel<'m>,
    rule: &Logged,
    settings: &Settings,
) -> Result<Marked<'m>, String> {
    let steps = rule.in_steps(settings);
    let marked = Marked::in_steps(model, &rule.text, steps, settings.stack_pointer_limit);
    marked.map_err(|why| format!("the rule `{}`: {why}", rule.name))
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

fn candidates<'l>(
    model: &TargetModel,
    all: impl IntoIterator<Item = &'l Logged>,
) -> Result<Vec<Candidate<'l>>, String> {
    let all = all.into_iter().map(|logged| {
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
fn choose<'l>(
    cases: &Arc<KnownCases>,
    old: &'l OldRules,
    new: &'l [Logged],
    settings: &Settings,
) -> Result<(Vec<Chosen>, Vec<String>), String> {
    let model = cases.model;
    let known = candidates(model, old.all())?;
    let refused = candidates(model, &old.refused)?;
    let mut found = candidates(model, new)?;
    found.retain(|new| !known.iter().chain(&refused).any(|old| old.same == new.same));
    let is_taken = |name: &str| old.all().chain(&old.refused).any(|rule| rule.name == name);
    let (mut chosen, mut not_compared) = (Vec::<Chosen>::new(), vec![]);
    // Only for rules that are compared, because each one can be a question for the solver. Without
    // the mark, a rule whose result must not be in the stack pointer would count as one that fits
    // there too.
    let mut marks = HashMap::<&str, Result<Rule, String>>::new();
    // The one that was just found is the best for its pattern.
    let is_old = |rule: &&Candidate| old.rules.iter().any(|old| old.name == rule.logged.name);
    for old_rule in known.iter().filter(is_old) {
        // The search has the best ones first.
        for new_rule in found.iter().filter(|new| new.is_for_the_same(old_rule)) {
            let mut compare = |own: &Candidate<'l>, other: &Candidate<'l>| {
                let mut marked = |one: &Candidate<'l>| {
                    let mark = marks.entry(&one.logged.text).or_insert_with(|| {
                        let marked = mark(model, one.logged, settings);
                        marked.map(|marked| marked.rule().clone())
                    });
                    mark.clone()
                };
                let both = marked(own).and_then(|own| Ok((own, marked(other)?)));
                let (compared, why) = match both {
                    Ok((own, other)) => (beside(cases, &own, &other)?, String::new()),
                    Err(why) => (None, format!(": {why}")),
                };
                if compared.is_none() {
                    not_compared.push(format!(
                        "the tool does not know all costs of `{}`, or of `{}` of the search{why}",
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
                    is_taken(name) || others.any(|other| other == name)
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

/// See [`beside`]. An estimate says nothing, because there can be a cheaper way.
fn judge(own: &Rule, comparisons: Vec<Known>) -> Option<Beside> {
    let sides = all_cases(comparisons).ok()?;
    let is_known = !sides.iter().any(|side| side.is_estimate);
    let is_as_good = |side: &Sides| side.before.is_some() && side.before <= side.after;
    is_known.then(|| Beside {
        is_worse: !sides.is_empty() && sides.iter().all(Sides::is_dearer),
        is_useless: sides.iter().all(is_as_good),
        costs: shown_costs(own, sides.iter()),
    })
}

/// Compares `own` with `other`. `None` if nobody knows the costs for all constants.
///
/// For the constants that fit into `own`, the other rules of the run do not have to be there, also
/// for the comparison with all of them (Q650). Both rules have the same pattern, so the only way
/// without `own` is `other` itself. It is still there beside more rules, and they can only add
/// cheaper ways. A last resort, such as the opposite condition, would need a rule with another
/// pattern.
///
/// **Nothing compares the constants that only fit into `other`.** For them, the run can have a last
/// resort that is cheaper. Today it never wins against a rule, so `other` makes them slower. Q337 b
/// removes the cause, and is not built yet. docs/harnesses.md has an example.
fn beside(cases: &Arc<KnownCases>, own: &Rule, other: &Rule) -> Result<Option<Beside>, String> {
    // They can have the same name.
    let named = |name: &str, rule: &Rule| Rule {
        name: name.into(),
        ..rule.clone()
    };
    let set = RuleSet {
        rules: vec![named("own", own), named("other", other)],
    };
    let compared = compare_all(cases, iter::once((&set, &set.rules[0])), judge);
    Ok(compared.map_err(|(_, error)| error)?.pop().flatten())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use rules::work_list::{State, WorkList};
    use serde_json::json;

    use super::*;
    use crate::{
        common::{LIMIT, model, model_within},
        hand_written::rule_file,
        proved::tests::arm,
        unnoticed::tests::{EQUAL, WITHOUT_EQUAL, or1k},
    };

    fn logged(text: &str, rule: &Rule) -> Logged {
        Logged {
            name: rule.name.clone(),
            text: text.into(),
            steps: None,
            call: 0,
            number: 0,
            changed: 0,
        }
    }

    fn all_logged(model: &TargetModel, text: &str) -> Vec<Logged> {
        let rules = RuleSet::split(model, text).unwrap();
        rules
            .iter()
            .map(|(text, rule)| logged(text, rule))
            .collect()
    }

    /// Both use flags that they write, so both are possible equally late. Only the old one writes
    /// its result once, so only its result can be the stack pointer.
    #[test]
    fn a_rule_whose_result_cannot_be_the_stack_pointer_replaces_none_that_can() {
        const OLD: &str = "select lower\n  (add $a #c)\n  if c < 0\n  CMP_R rn=$a rm=$a\n  \
                           MOV_R rd=$copy rm=$a\n  \
                           SUB_I_COND rd=$copy -> $less rn=$copy imm=-c cond=eq\n  \
                           MOV_R rd=$dst rm=$less";
        const SHORT: &str = "select lower\n  (add $a #c)\n  if c < 0\n  CMP_R rn=$a rm=$a\n  \
                             SUB_I_COND rd=$a -> $dst rn=$a imm=-c cond=eq";
        const ONCE: &str = "select lower\n  (add $a #c)\n  if c < 0\n  SUB_I rd=$dst rn=$a imm=-c";
        let model = arm();
        let cases = KnownCases::new(model);
        let old = with_found(all_logged(model, OLD), None);
        for (new, count) in [(SHORT, 0), (ONCE, 1)] {
            let new = all_logged(model, new);
            let (chosen, not_compared) = choose(&cases, &old, &new, &Settings::new(LIMIT)).unwrap();
            assert_eq!(
                (chosen.len(), not_compared),
                (count, vec![]),
                "{}",
                new[0].text
            );
        }
    }

    /// Q640: the same comparison as for the rules of agents. A value in between does not matter, and
    /// one more register does.
    #[test]
    fn a_better_rule_can_have_values_in_between() {
        let model = model("toymin");
        let rule = |steps: &str| all_logged(model, &format!("select add\n  (add $a $b)\n{steps}"));
        let short = "  MOV rd=$t ra=$a\n  ADD rd=$dst ra=$t rb=$b";
        let two = "  MOV rd=$t ra=$a\n  MOV rd=$u ra=$b\n  ADD rd=$dst ra=$t rb=$u";
        let long = "  MOV rd=$t ra=$a\n  MOV rd=$u ra=$t\n  MOV rd=$v ra=$u\n  \
                    ADD rd=$dst ra=$v rb=$b";
        for (old, new, count) in [(long, short, 1), (two, short, 1), (long, two, 0)] {
            let old = with_found(rule(old), None);
            let settings = Settings::new(LIMIT);
            let chosen = choose(&KnownCases::new(model), &old, &rule(new), &settings).unwrap();
            assert_eq!((chosen.0.len(), chosen.1), (count, vec![]), "{new}");
        }
    }

    /// The new rule is only better for the constants that fit into it. For the others, the old one
    /// stays, although the run has a last resort that seems cheaper. This is no test of the second
    /// comparison (Q650): with only two rules, the first one keeps the old rule already.
    #[test]
    fn a_better_rule_must_be_there_for_all_constants() {
        let model = or1k();
        let old = EQUAL.replace("rd=$dst ra=$c rb=$b", "rd=$t ra=$c rb=$b");
        let old = old + "\nORI rd=$u ra=$t imm=0\nORI rd=$v ra=$u imm=0\nORI rd=$dst ra=$v imm=0";
        let new = "MOVHI rd=$t imm=0\nORI rd=$u ra=$t imm=c\nSFEQ ra=$a rb=$u";
        let new = EQUAL.replace("SFEQI ra=$a imm=c", new);
        for (condition, count) in [("", 0), ("if c >= 0 && c < 100\n", 1)] {
            let with = |rule: &str| rule.replacen("$c)\n", &format!("$c)\n{condition}"), 1);
            let run = [&[&*with(&old)], &WITHOUT_EQUAL[..]].concat().join("\n\n");
            let old = with_found(all_logged(model, &run), None);
            let new = all_logged(model, &with(&new));
            let settings = Settings::new(LIMIT);
            let (chosen, not_compared) =
                choose(&KnownCases::new(model), &old, &new, &settings).unwrap();
            assert_eq!((chosen.len(), not_compared), (count, vec![]), "{condition}");
        }
    }

    /// There can be a cheaper way, so the old rule stays, and the output says so.
    #[test]
    fn an_estimate_compares_nothing() {
        let model = model("toymin");
        let rules = "select own\n  (add $a $b)\n  MOV rd=$copy ra=$a\n  ADD rd=$dst ra=$copy rb=$b\n\n\
                     select other\n  (add $a $b)\n  ADD rd=$dst ra=$a rb=$b";
        let set = RuleSet::parse(model, rules).unwrap();
        for is_estimate in [false, true] {
            let compared = compare_all(
                &KnownCases::new(model),
                iter::once((&set, &set.rules[0])),
                |own, comparisons| {
                    let mut sides = all_cases(comparisons).unwrap();
                    sides[0].is_estimate = is_estimate;
                    judge(own, vec![Ok(sides)]).map(|beside| beside.is_worse)
                },
            );
            assert_eq!(compared.unwrap(), [(!is_estimate).then_some(true)]);
        }
    }

    /// The solver has no time to say whether the new immediate always fits where the old rule is for.
    #[test]
    fn a_rule_without_known_costs_stays_and_is_listed() {
        let model = model_within("toymin", Duration::ZERO);
        let start = "select odd\n  (mul $a #c)\n  if c * 3 == 21\n  ";
        let old = format!("{start}MOV rd=$copy ra=$a\n  SUB rd=$dst ra=$copy rb=$a");
        let new = format!("{start}ADDI rd=$dst ra=$a imm=c * 5");
        let old = with_found(all_logged(model, &old), None);
        let new = all_logged(model, &new);
        let settings = Settings::new(LIMIT);
        let (chosen, not_compared) =
            choose(&KnownCases::new(model), &old, &new, &settings).unwrap();
        assert!(chosen.is_empty());
        let [listed] = &not_compared[..] else {
            panic!("{not_compared:?}")
        };
        assert!(
            listed.contains("does not know all costs of `odd`")
                && listed.ends_with("of the search"),
            "{listed}"
        );
    }

    /// The register after `->` is part of what a rule does.
    #[test]
    fn a_result_in_a_fixed_register_is_another_one() {
        let model = model("toymin");
        let sp = "select one\n  (add sp #c) -> sp\n  ADDI rd=sp ra=sp imm=c";
        let any = "select one\n  (add sp #c)\n  ADDI rd=$dst ra=sp imm=c";
        let all = all_logged(model, &format!("{sp}\n\n{}", any.replace("one", "two")));
        let all = candidates(model, &all).unwrap();
        let [sp, any] = &all[..] else {
            panic!("{}", all.len())
        };
        assert!(sp.is_for_the_same(sp) && any.is_for_the_same(any));
        assert!(!sp.is_for_the_same(any) && !any.is_for_the_same(sp));
    }

    /// The list can be complete and still worse: an optional entry has no rule any more.
    #[test]
    fn no_entry_of_the_work_list_gets_worse() {
        let model = model("toymin");
        let cases = KnownCases::new(model);
        let settings = Settings::new(LIMIT);
        let text = std::fs::read_to_string(rule_file("toymin")).unwrap();
        let all = all_logged(model, &text);
        let marked: Vec<_> = all
            .iter()
            .map(|rule| mark(model, rule, &settings).unwrap())
            .collect();
        let rules = || marked.iter().map(|marked| marked.rule().clone());
        let before = WorkList::new(
            model,
            &RuleSet {
                rules: rules().collect(),
            },
        )
        .unwrap();
        let only_optional = |index: &usize| {
            let rules = rules().enumerate().filter(|(other, _)| other != index);
            let rules = rules.map(|(_, rule)| rule).collect();
            let after = WorkList::new(model, &RuleSet { rules }).unwrap();
            let mut entries = before.entries.iter().zip(&after.entries);
            let is_lost = entries
                .any(|(old, new)| old.state == State::Covered && new.state != State::Covered);
            is_lost && missing(&after).is_empty() && after.refused.is_none()
        };
        let index = (0..marked.len()).find(only_optional).unwrap();
        let better = json!({
            "part": "again", "search": "found", "search_log": "", "proof_seconds": 1.0,
            "question_seconds": 1.0, "prover": ::search::Versions::current(), "replaced": [],
            "never_used": [], "stack_pointer": [], "proofs": [],
        });
        let better: BetterRules = serde_json::from_value(better).unwrap();
        let old = with_found(all, None);
        let check = |marked: &[Marked]| check_list(&cases, &old, &better, marked, &settings);
        check(&marked).unwrap();
        let mut fewer = marked.clone();
        fewer.remove(index);
        let error = check(&fewer).unwrap_err();
        assert!(error.contains("would no longer be covered"), "{error}");
    }
}
