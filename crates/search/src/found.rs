//! What a search has found, for people, for the work list and for a run that
//! continues later.
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fmt,
    num::NonZero,
    thread,
    time::{Duration, Instant},
};

use model::TargetModel;
use prover::solver_version;
use rules::{
    Action, Node, Rule, RuleSet,
    work_list::{Search, SearchState, WorkList},
};
use serde::{Deserialize, Serialize};

use crate::{
    candidates,
    constant::single_constants,
    judge::{Group, Judged, Judging, judge, judge_and_say},
    pairs::{Again, Last, Pairs, Search as PairSearch},
    parallel::try_in_parallel,
    pattern::{Pattern, by_shape, patterns},
    progress::{Decisions, Looked, Progress},
    reading::{Read, read},
};

/// How many candidates with two instructions are kept for each pattern. If these do not
/// decide it, its shape is searched again for those behind them.
pub const MOST: usize = 4096;

/// How long the solver may take for one candidate, if nobody says otherwise. With it,
/// everything was decided on all eight ISAs, also on a very busy computer.
pub const LIMIT: Duration = Duration::from_secs(60);

/// How long the search may look for sequences for all patterns of one shape. If the time
/// is over, the result names these patterns as not searched.
pub const SHAPE_LIMIT: Duration = Duration::from_secs(30 * 60);

/// What [`find`] compares with the operations, for the report of a run. It must say
/// exactly what was tried. [`Found::gaps`] has the exceptions.
pub const TRIED: &str = "single instructions and sequences of two";

/// The result of comparing every instruction of an ISA with every operation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    pub isa: String,
    pub versions: Versions,
    /// For the solver and one candidate.
    pub limit_seconds: u64,
    pub compared: Vec<Compared>,
    /// Instructions that no sequence was tried with, because they cannot run here,
    /// with the reason.
    pub cannot_run: Vec<String>,
    /// Instructions for which there can be more constants than the search has looked
    /// at.
    pub left_out: Vec<String>,
    /// Sequences that apply to none of the constants that are tried.
    pub never_applied: usize,
    /// Patterns that were only compared with single instructions, because the time for
    /// sequences was over.
    pub not_searched: Vec<String>,
    /// Patterns with candidates that were left out without being compared. So nobody
    /// knows that nothing fits them.
    pub not_compared: Vec<String>,
    /// Patterns with several operations that one instruction does.
    pub larger: Vec<Compared>,
    /// Instructions that no pattern was found for by reading what they do, with the
    /// reason.
    pub unread: Vec<Unread>,
}

/// What the result depends on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Versions {
    /// The revision of `isa-spec`. `None` if it is a folder on this computer, which
    /// can change at any time.
    pub specification: Option<String>,
    /// A hash of the source code that can change the result, and of the versions of
    /// all Rust libraries.
    pub tool: String,
    /// Another version can decide other candidates in time.
    pub z3: String,
}

/// The result for one pattern.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Compared {
    pub pattern: String,
    /// The text of each proved rule. Whoever uses one must prove it again.
    pub proved: Vec<String>,
    pub undecided: Vec<Undecided>,
}

/// An instruction that could not be read as a pattern.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unread {
    pub instruction: String,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Undecided {
    pub rule: String,
    pub reason: String,
}

impl Versions {
    pub fn current() -> Self {
        let specification = env!("VB_SPECIFICATION");
        Self {
            specification: (!specification.is_empty()).then(|| specification.into()),
            tool: env!("VB_TOOL").into(),
            z3: solver_version().into(),
        }
    }

    /// Whether a result of this version is also right for another one. Never without
    /// a revision, because the specification can have changed.
    pub fn allow(&self, other: &Self) -> bool {
        self.specification.is_some() && self == other
    }
}

/// What the search did for one pattern. The numbers do not depend on how busy the
/// computer is, but the time does.
#[derive(Clone, Copy, Debug, Default)]
pub struct Work {
    pub candidates: usize,
    /// Candidates that the solver was asked about.
    pub questions: usize,
    /// For all decisions, without looking for candidates.
    pub time: Duration,
}

/// What the whole search did.
#[derive(Clone, Debug, Default)]
pub struct Works {
    /// For each pattern, in the order of the catalogue.
    pub patterns: Vec<Work>,
    /// For looking for candidates with one and with two instructions.
    pub looking: [Duration; 2],
    pub pairs: Pairs,
    /// How often the solver was asked for a single constant.
    pub constants: usize,
}

/// Compares every instruction and every sequence of two with every operation of the
/// catalogue, and proves the matches. `limit` is for the solver and one candidate.
/// Uses all processors.
///
/// An error means that a question about the target has no answer, or that the prover or
/// the random tester has a mistake.
pub fn find(model: &TargetModel, limit: Duration, progress: &Progress) -> Result<Found, String> {
    let (mut found, _) = find_and_measure(model, &patterns(), 2, limit, progress)?;
    progress.say("larger patterns: begin");
    (found.larger, found.unread) = find_larger(model, limit)?;
    progress.say("larger patterns: end");
    Ok(found)
}

/// Reads what each instruction does as a pattern with several operations, and proves
/// the rules. Also gives the instructions for which this does not work, with the reason.
/// `limit` is for the solver and one candidate.
pub fn find_larger(
    model: &TargetModel,
    limit: Duration,
) -> Result<(Vec<Compared>, Vec<Unread>), String> {
    let Read {
        patterns,
        with_cases,
        mut unread,
    } = read(model, &patterns())?;
    let mut texts = Texts::new(model);
    let mut larger = vec![];
    let mut wrong = vec![];
    // Instructions with their operands, for patterns with a proved rule.
    let mut used: Vec<Action> = vec![];
    for mut patterns in [patterns, with_cases] {
        for rules in &mut patterns {
            rules.retain(|rule| !used.contains(&rule.action));
        }
        patterns.retain(|rules| !rules.is_empty());
        let groups: Vec<_> = patterns.into_iter().map(Group::new).collect();
        let judged = judge(model, &groups, limit, threads())?;
        for (group, judged) in groups.into_iter().zip(judged) {
            // If one instruction is proved for a pattern, the complete patterns of the
            // others are only tried if they were wrong for this one. So a rule can be
            // missing: an instruction that was not tried or not decided can be wrong
            // here, and right for its complete pattern.
            let is_proved = !judged.proved.is_empty();
            let pattern = group.candidates[0].pattern.clone();
            for (place, rule) in group.candidates.into_iter().enumerate() {
                if judged.wrong.contains(&place) {
                    wrong.push(rule);
                } else if is_proved {
                    used.push(rule.action);
                }
            }
            let compared = texts.compared(&pattern, judged);
            if !compared.proved.is_empty() || !compared.undecided.is_empty() {
                larger.push(compared);
            }
        }
    }
    // Nothing else says that reading these did not work.
    let is_read = |form: usize| {
        let mut steps = used.iter().flat_map(|action| match action {
            Action::Select(steps) => &steps[..],
            Action::Rewrite(_) => &[],
        });
        steps.any(|step| step.form == form)
    };
    for rule in wrong {
        let form = rule.steps()[0].form;
        let instruction = model.syntax.forms[form].form.name.clone();
        let reason = format!("it does not always do {}", rule.pattern.text(model));
        // One reason is enough.
        if !is_read(form) && !unread.iter().any(|known| known.instruction == instruction) {
            unread.push(Unread {
                instruction,
                reason,
            });
        }
    }
    Ok((larger, unread))
}

fn threads() -> usize {
    thread::available_parallelism().map_or(1, NonZero::get)
}

/// Writes rules. Rule files allow each name once.
struct Texts<'m> {
    model: &'m TargetModel<'m>,
    names: HashMap<String, usize>,
}

impl<'m> Texts<'m> {
    fn new(model: &'m TargetModel<'m>) -> Self {
        Self {
            model,
            names: HashMap::new(),
        }
    }

    fn rule(&mut self, mut rule: Rule) -> String {
        let count = self.names.entry(rule.name.clone()).or_insert(0);
        *count += 1;
        if *count > 1 {
            rule.name += &format!(".{count}");
        }
        rule.text(self.model)
    }

    fn compared(&mut self, pattern: &Node, judged: Judged) -> Compared {
        let proved = judged.proved.into_iter();
        let proved = proved.map(|rule| self.rule(rule)).collect();
        let undecided = judged.undecided.into_iter();
        let undecided = undecided.map(|(rule, reason)| Undecided {
            rule: self.rule(rule),
            reason,
        });
        let undecided = undecided.collect();
        Compared {
            pattern: pattern.text(self.model),
            proved,
            undecided,
        }
    }
}

/// Like [`find`], for some patterns only, with one instruction or with at most two.
pub fn find_and_measure(
    model: &TargetModel,
    patterns: &[Pattern],
    instructions: usize,
    limit: Duration,
    progress: &Progress,
) -> Result<(Found, Works), String> {
    find_in_parts(model, patterns, instructions, limit, MOST, progress)
}

/// Like [`find_and_measure`], with `most` instead of [`MOST`]. It changes the time and
/// the memory, but not the result, unless [`SHAPE_LIMIT`] is over.
pub fn find_in_parts(
    model: &TargetModel,
    patterns: &[Pattern],
    instructions: usize,
    limit: Duration,
    most: usize,
    progress: &Progress,
) -> Result<(Found, Works), String> {
    let threads = threads();
    let mut works = Works {
        patterns: vec![Work::default(); patterns.len()],
        ..Works::default()
    };
    let start = Instant::now();
    progress.say("candidates with one instruction: begin");
    let (mut candidates, _) = candidates(model, patterns)?;
    let constants = single_constants(model, patterns, limit)?;
    for (all, more) in candidates.iter_mut().zip(constants.candidates) {
        all.extend(more);
    }
    works.constants = constants.questions;
    let left_out = constants.left_out;
    let not_compared = constants.not_compared;
    works.looking[0] = start.elapsed();
    let groups = candidates.into_iter().map(Group::new);
    let groups: Vec<_> = groups.collect();
    progress.say("candidates with one instruction: end, and decisions begin");
    let decisions = Decisions::new(progress, 1, model, patterns);
    let end = |index: usize, judged: &Judged| {
        decisions.end(
            index,
            groups[index].candidates.len(),
            judged,
            Looked::default(),
        );
    };
    let single = judge_and_say(model, &groups, limit, threads, &end)?;

    // Sequences that cost more than rules which cover everything are never better. With
    // the same cost, they can need fewer registers or bytes.
    let limits = single.iter().map(|judged| {
        let costs = judged.proved.iter().map(|rule| rule.cost(model));
        let costs = costs.collect::<Result<Vec<_>, _>>()?;
        Ok(match costs.into_iter().max() {
            _ if instructions == 1 => 0,
            Some(cost) if judged.is_complete => cost,
            _ => u32::MAX,
        })
    });
    let limits = limits.collect::<Result<Vec<_>, String>>()?;
    works.pairs = Pairs::new(patterns.len());
    let mut all_judging = BTreeMap::new();
    // Each shape is decided before the next one, so that its candidates are freed.
    let search = PairSearch {
        limits: &limits,
        time: SHAPE_LIMIT,
        most,
    };
    let decisions = Decisions::new(progress, 2, model, patterns);
    for (shape, same) in by_shape(patterns) {
        let known = |index: &usize| (*index, Judging::new(single[*index].proved.clone()));
        let mut judging: BTreeMap<_, _> = same.iter().map(|(index, _)| known(index)).collect();
        // The patterns that are not decided, with the last candidate of those that are
        // searched again.
        let mut open: BTreeMap<usize, Option<Last>> =
            same.iter().map(|(i, _)| (*i, None)).collect();
        let mut is_first = true;
        while !open.is_empty() {
            let start = Instant::now();
            let numbers: Vec<_> = open.keys().copied().collect();
            let again = open.into_iter().filter_map(|(index, last)| {
                let judging = &judging[&index];
                Some((
                    index,
                    Again {
                        last: last?,
                        judging,
                    },
                ))
            });
            let again: BTreeMap<_, _> = again.collect();
            let again = (!is_first).then_some(&again);
            is_first = false;
            let pairs = &mut works.pairs;
            pairs.add(model, shape, same.clone(), search, again, progress)?;
            works.looking[1] += start.elapsed();
            let pairs = &works.pairs;
            let is_done = |index: usize, judging: &Judging| {
                !pairs.last.contains_key(&index) || !judging.is_open()
            };
            let decide = |index: &usize| {
                let index = *index;
                let mut judging = match pairs.not_searched.contains(&index) {
                    // Nothing that was found for it before counts.
                    true => known(&index).1,
                    false => judging[&index].clone(),
                };
                let has_more = pairs.last.contains_key(&index);
                judging.go_on(model, &pairs.candidates[index], has_more, limit)?;
                if is_done(index, &judging) {
                    let looked = pairs.looked.get(&shape).copied().unwrap_or_default();
                    decisions.end(index, pairs.agreed[index], &judging.judged, looked);
                }
                Ok(judging)
            };
            let decided = try_in_parallel(&numbers, decide, |_: &String| true)?;
            open = BTreeMap::new();
            for (index, decided) in numbers.into_iter().zip(decided) {
                if !is_done(index, &decided) {
                    open.insert(index, pairs.last.get(&index).cloned());
                }
                judging.insert(index, decided);
            }
        }
        for (index, _) in same {
            // Free their memory.
            works.pairs.candidates[index] = vec![];
        }
        all_judging.append(&mut judging);
    }
    let mut judged: Vec<_> = all_judging.into_values().map(|j| j.judged).collect();
    let never_applied = works
        .pairs
        .effort
        .iter()
        .map(|(_, effort)| effort.never_applied);
    let never_applied = never_applied.sum();
    let of_constants = constants.undecided;
    for (index, (all, single)) in judged.iter_mut().zip(single).enumerate() {
        works.patterns[index] = Work {
            candidates: groups[index].candidates.len() + works.pairs.agreed[index],
            questions: single.questions + all.questions,
            time: single.time + all.time,
        };
        all.undecided.splice(0..0, single.undecided);
        all.undecided.extend(of_constants[index].iter().cloned());
    }

    let mut texts = Texts::new(model);
    let compared = patterns.iter().zip(judged);
    let compared = compared.map(|(pattern, judged)| texts.compared(&pattern.node, judged));
    let not_searched = works.pairs.not_searched.iter();
    let not_searched = not_searched.map(|index| patterns[*index].node.text(model));
    let not_compared = works.pairs.not_compared.union(&not_compared);
    let found = Found {
        isa: model.machine.name.clone(),
        versions: Versions::current(),
        limit_seconds: limit.as_secs(),
        compared: compared.collect(),
        cannot_run: works.pairs.left_out.iter().cloned().collect(),
        left_out: left_out.into_iter().collect(),
        never_applied,
        not_searched: not_searched.collect(),
        not_compared: not_compared
            .map(|index| patterns[*index].node.text(model))
            .collect(),
        larger: vec![],
        unread: vec![],
    };
    Ok((found, works))
}

impl Found {
    /// As if everything else had been compared, and no instruction did more than one
    /// operation. For tests.
    pub fn complete(model: &TargetModel, limit: Duration, compared: Vec<Compared>) -> Self {
        Self {
            isa: model.machine.name.clone(),
            versions: Versions::current(),
            limit_seconds: limit.as_secs(),
            compared,
            cannot_run: vec![],
            left_out: vec![],
            never_applied: 0,
            not_searched: vec![],
            not_compared: vec![],
            larger: vec![],
            unread: vec![],
        }
    }

    /// Text that [`Self::read`] understands.
    pub fn save(&self) -> String {
        let text = serde_json::to_string_pretty(self);
        text.expect("it has only texts and numbers") + "\n"
    }

    /// Reads a saved result. `None` if it is of another ISA, of another version of the
    /// specification, the tool or Z3, or of a specification without a version. Then the
    /// search must run again.
    pub fn read(text: &str, isa: &str) -> Result<Option<Self>, String> {
        // Another version can have other fields, so they must not be read before this.
        #[derive(Deserialize)]
        struct Head {
            isa: String,
            versions: Versions,
        }
        let head: Head = serde_json::from_str(text).map_err(|error| error.to_string())?;
        if head.isa != isa || !head.versions.allow(&Versions::current()) {
            return Ok(None);
        }
        let found = serde_json::from_str(text).map_err(|error| error.to_string())?;
        Ok(Some(found))
    }

    /// Every proved rule.
    pub fn rules(&self) -> impl Iterator<Item = &str> {
        self.rules_for_operations().chain(proved(&self.larger))
    }

    /// The proved rules for one operation, which a run takes.
    pub fn rules_for_operations(&self) -> impl Iterator<Item = &str> {
        proved(&self.compared)
    }

    /// What was not compared with the operations of the catalogue, a line for each reason.
    /// Nobody may read a missing rule as "nothing fits" without these.
    pub fn gaps(&self) -> Vec<String> {
        let mut gaps = vec![];
        if self.never_applied > 0 {
            gaps.push(format!(
                "{} sequences were not compared, because they apply to none of the constants that \
                 were tried.",
                self.never_applied
            ));
        }
        if !self.not_compared.is_empty() {
            let all = self.not_compared.join(", ");
            gaps.push(format!(
                "Some candidates were not compared, so it is not known that nothing fits these: \
                 {all}"
            ));
        }
        let not_searched = self.not_searched.iter();
        gaps.extend(not_searched.map(|pattern| {
            format!("Not searched for sequences, because the time was over: {pattern}")
        }));
        let reasons = self.cannot_run.iter().chain(&self.left_out);
        gaps.extend(
            reasons.map(|reason| format!("Not compared to the end: {}", reason.replace('\n', " "))),
        );
        gaps
    }

    /// The larger patterns with a proved rule. Those that differ only in one number are
    /// one line, such as `(add $a (shl $b N)), N from 1 to 31`.
    pub fn larger_patterns(&self) -> Vec<String> {
        let mut groups: BTreeMap<String, BTreeSet<Vec<i64>>> = BTreeMap::new();
        for compared in self.larger.iter().filter(|c| !c.proved.is_empty()) {
            let mut numbers = vec![];
            let words = compared.pattern.split(' ').map(|word| {
                let number = word.trim_end_matches(')');
                let Ok(value) = number.parse() else {
                    return word.to_owned();
                };
                numbers.push(value);
                format!("N{}", &word[number.len()..])
            });
            let key = words.collect::<Vec<_>>().join(" ");
            groups.entry(key).or_default().insert(numbers);
        }
        let mut lines = vec![];
        for (key, all) in groups {
            let first = all.first().expect("a group is never empty");
            let varies = |index: &usize| all.iter().any(|n| n[*index] != first[*index]);
            let varying: Vec<_> = (0..first.len()).filter(varies).collect();
            let shown = |numbers: &[i64], hidden: Option<usize>| {
                let mut parts = key.split('N');
                let mut text = parts.next().unwrap_or_default().to_owned();
                for (index, (number, part)) in numbers.iter().zip(parts).enumerate() {
                    text += &match hidden {
                        Some(hidden) if hidden == index => "N".into(),
                        _ => number.to_string(),
                    };
                    text += part;
                }
                text
            };
            let [index] = varying[..] else {
                lines.extend(all.iter().map(|numbers| shown(numbers, None)));
                continue;
            };
            let values: Vec<_> = all.iter().map(|numbers| numbers[index]).collect();
            let (low, high) = (values[0], values[values.len() - 1]);
            let list = match high - low + 1 == values.len() as i64 {
                true => format!("from {low} to {high}"),
                false => format!(
                    "= {}",
                    values
                        .iter()
                        .map(i64::to_string)
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            };
            lines.push(format!("{}, N {list}", shown(first, Some(index))));
        }
        lines
    }

    /// Says at each entry of a work list what one or two instructions can do for it. A
    /// sequence has the names of both with a `+`.
    pub fn add_to(&self, model: &TargetModel, list: &mut WorkList) -> Result<(), String> {
        let instructions = |rules: &mut dyn Iterator<Item = &str>| {
            let mut names: Vec<String> = vec![];
            for text in rules {
                for rule in RuleSet::parse(model, text)?.rules {
                    let steps = rule.steps().iter();
                    let steps = steps.map(|step| &*model.syntax.forms[step.form].form.name);
                    let name = steps.collect::<Vec<_>>().join(" + ");
                    if !names.contains(&name) {
                        names.push(name);
                    }
                }
            }
            Ok::<_, String>(names)
        };
        for entry in &mut list.entries {
            let Some(search) = &mut entry.search else {
                continue;
            };
            let compared = self.compared.iter();
            let general = compared.filter(|c| entry.served_by.contains(&c.pattern));
            let general: Vec<_> = general.collect();
            if general.is_empty() {
                return Err(format!("the search has no pattern for {}", entry.name));
            }
            let proved = general.iter().flat_map(|c| &c.proved);
            let proved = instructions(&mut proved.map(String::as_str))?;
            let undecided = general.iter().flat_map(|c| &c.undecided);
            let undecided = instructions(&mut undecided.map(|u| u.rule.as_str()))?;

            // Patterns of the same operation, with other operands.
            let heads: Vec<_> = entry.served_by.iter().map(|p| head(p)).collect();
            let special = self.compared.iter().filter(|compared| {
                let head = head(&compared.pattern);
                head.is_some()
                    && heads.contains(&head)
                    && !entry.served_by.contains(&compared.pattern)
            });
            let special: Vec<_> = special.collect();
            let with_numbers = special.iter().flat_map(|c| &c.proved);
            let mut with_numbers = instructions(&mut with_numbers.map(String::as_str))?;
            with_numbers.retain(|name| !proved.contains(name));
            let special = special.iter().flat_map(|c| &c.undecided);
            let special = instructions(&mut special.map(|u| u.rule.as_str()))?;

            let mut names = general.iter().map(|c| &c.pattern);
            let is_searched = !names.any(|pattern| self.not_searched.contains(pattern));
            let mut names = general.iter().map(|c| &c.pattern);
            let is_compared = self.cannot_run.is_empty()
                && !names.any(|pattern| self.not_compared.contains(pattern));
            let state = match (&proved[..], &undecided[..]) {
                ([], []) if !is_searched => SearchState::NotSearched,
                ([], []) if is_compared => SearchState::NothingFits,
                ([], _) => SearchState::Undecided,
                _ => SearchState::Found,
            };
            *search = Search {
                state,
                instructions: proved,
                only_with_numbers: with_numbers,
                undecided,
                undecided_with_numbers: special,
            };
        }
        Ok(())
    }
}

fn proved(compared: &[Compared]) -> impl Iterator<Item = &str> {
    let all = compared.iter();
    all.flat_map(|compared| compared.proved.iter().map(String::as_str))
}

/// The operations of a pattern with registers, without their operands. A pattern
/// without a register has no version for any registers.
fn head(pattern: &str) -> Option<&str> {
    let operand = pattern.find(['$', '#'])?;
    pattern.contains('$').then(|| &pattern[..operand])
}

/// A rule file. Everything besides the proved rules is a comment.
impl fmt::Display for Found {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let all = || self.compared.iter().chain(&self.larger);
        let undecided = || all().flat_map(|c| &c.undecided);
        writeln!(
            f,
            "; What one or two instructions of {} can do. {} rules are proved. {} candidates were \
             not decided, with {} seconds for each.",
            self.isa,
            self.rules().count(),
            undecided().count(),
            self.limit_seconds
        )?;
        for gap in self.gaps() {
            writeln!(f, "; {gap}")?;
        }
        let larger = self.larger_patterns();
        if !larger.is_empty() {
            writeln!(f, "; Larger patterns that one instruction does:")?;
        }
        for pattern in larger {
            writeln!(f, ";   {pattern}")?;
        }
        let mut unread: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for Unread {
            instruction,
            reason,
        } in &self.unread
        {
            unread.entry(reason).or_default().push(&**instruction);
        }
        for (reason, instructions) in unread {
            let (reason, all) = (reason.replace('\n', " "), instructions.join(", "));
            writeln!(f, "; Not read as a pattern, because {reason}: {all}")?;
        }
        for rule in self.rules() {
            write!(f, "\n{rule}")?;
        }
        for Undecided { rule, reason } in undecided() {
            writeln!(f, "\n; Not decided: {}", reason.replace('\n', " "))?;
            for line in rule.lines() {
                writeln!(f, "; {line}")?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    /// Keeping only the best candidates of each pattern never changes the result: if they
    /// are not enough, the shape is searched again.
    #[test]
    fn finds_the_same_with_few_candidates() {
        for (isa, limit, wanted) in [
            // The 24 best candidates of the first one are wrong, and the next one is right.
            // The second one has 74 candidates, all wrong, and the third one many for
            // different constants.
            (
                "toymin",
                LIMIT,
                [
                    "(branch (eq $a -1) @l)",
                    "(fshl #c #d $a)",
                    "(addsats $a #c)",
                ],
            ),
            // One right rule with one instruction is better than some of these.
            (
                "toyshort",
                LIMIT,
                ["(bfxu #c #d $a)", "(add $a #c)", "(or $a $b)"],
            ),
            // The solver has no time, so all of them are undecided.
            (
                "toymin",
                Duration::ZERO,
                ["(leu $a 1)", "(ne $a -1)", "(fshl $a #c $b)"],
            ),
        ] {
            let mut targets = cli::targets().into_iter();
            let (machine, abi) = targets.find(|(m, _)| m.name == isa).unwrap();
            let model = TargetModel::derive(&machine, &abi).unwrap();
            let mut patterns = patterns();
            patterns.retain(|p| wanted.contains(&&*p.node.text(&model)));
            assert_eq!(patterns.len(), wanted.len());
            let find = |most: usize| {
                let lines = Mutex::new(vec![]);
                let write = |line: &str| lines.lock().unwrap().push(line.to_owned());
                let progress = Progress::new(&write);
                let start = Instant::now();
                let (found, works) =
                    find_in_parts(&model, &patterns, 2, limit, most, &progress).unwrap();
                let lines = lines.into_inner().unwrap();
                let again = lines.iter().filter(|line| line.contains("searched again"));
                let again = again.count();
                // An abort must not lose the names of undecided patterns.
                for (pattern, compared) in patterns.iter().zip(&found.compared) {
                    let name = format!(" undecided for {}", pattern.node.text(&model));
                    let is_named = lines.iter().any(|line| line.ends_with(&name));
                    assert_eq!(is_named, !compared.undecided.is_empty(), "{name}");
                }
                println!("{isa}, {most}: {again} times again, {:?}", start.elapsed());
                (found, works.pairs.agreed, again)
            };
            let all = find(usize::MAX);
            assert_eq!(all.2, 0);
            let is_undecided = |compared: &Compared| !compared.undecided.is_empty();
            let mut compared = all.0.compared.iter();
            assert_eq!(limit.is_zero(), compared.all(is_undecided), "{isa}");
            for most in [1, 2, 10] {
                let some = find(most);
                assert!(some.2 > 0, "{isa}, {most}");
                assert_eq!(some.0, all.0, "{isa}, {most}");
                assert_eq!(some.1, all.1, "{isa}, {most}");
            }
        }
    }
}
