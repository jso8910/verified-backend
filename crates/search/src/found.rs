//! What a search has found, for people, for the work list and for a run that
//! continues later.
use std::{
    collections::HashMap,
    fmt, mem,
    num::NonZero,
    thread,
    time::{Duration, Instant},
};

use model::TargetModel;
use prover::solver_version;
use rules::{
    Rule, RuleSet,
    work_list::{Search, SearchState, WorkList},
};
use serde::{Deserialize, Serialize};

use crate::{
    candidates,
    constant::single_constants,
    judge::{Group, judge},
    pairs::{Pairs, pairs},
    pattern::{Pattern, patterns},
};

/// How long the solver may take for one candidate, if nobody says otherwise. With it,
/// everything was decided on all eight ISAs, also on a very busy computer.
pub const LIMIT: Duration = Duration::from_secs(60);

/// How long the search may look for sequences for all patterns of one shape. If the time
/// is over, the result names these patterns as not searched.
pub const SHAPE_LIMIT: Duration = Duration::from_secs(30 * 60);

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
pub fn find(model: &TargetModel, limit: Duration) -> Result<Found, String> {
    find_and_measure(model, &patterns(), 2, limit).map(|(found, _)| found)
}

/// Like [`find`], for some patterns only, with one instruction or with at most two.
pub fn find_and_measure(
    model: &TargetModel,
    patterns: &[Pattern],
    instructions: usize,
    limit: Duration,
) -> Result<(Found, Works), String> {
    let threads = thread::available_parallelism().map_or(1, NonZero::get);
    let mut works = Works {
        patterns: vec![Work::default(); patterns.len()],
        ..Works::default()
    };
    let start = Instant::now();
    let (mut candidates, _) = candidates(model, patterns)?;
    let constants = single_constants(model, patterns, limit)?;
    for (all, more) in candidates.iter_mut().zip(constants.candidates) {
        all.extend(more);
    }
    works.constants = constants.questions;
    let left_out = constants.left_out;
    works.looking[0] = start.elapsed();
    let groups = candidates.into_iter().map(Group::new);
    let groups: Vec<_> = groups.collect();
    let single = judge(model, &groups, limit, threads)?;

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
    let start = Instant::now();
    works.pairs = pairs(model, patterns, &limits, SHAPE_LIMIT)?;
    works.looking[1] = start.elapsed();
    let never_applied = works
        .pairs
        .effort
        .iter()
        .map(|(_, effort)| effort.never_applied);
    let never_applied = never_applied.sum();
    let candidates = mem::take(&mut works.pairs.candidates).into_iter();
    let both = candidates.zip(&single).map(|(candidates, single)| Group {
        proved: single.proved.clone(),
        candidates,
    });
    let both: Vec<_> = both.collect();
    let mut judged = judge(model, &both, limit, threads)?;
    let of_constants = constants.undecided;
    for (index, (all, single)) in judged.iter_mut().zip(single).enumerate() {
        works.patterns[index] = Work {
            candidates: groups[index].candidates.len() + both[index].candidates.len(),
            questions: single.questions + all.questions,
            time: single.time + all.time,
        };
        all.undecided.splice(0..0, single.undecided);
        all.undecided.extend(of_constants[index].iter().cloned());
    }

    let mut names = HashMap::new();
    let mut text = |mut rule: Rule| {
        // Rule files allow each name once.
        let count = names.entry(rule.name.clone()).or_insert(0);
        *count += 1;
        if *count > 1 {
            rule.name += &format!(".{count}");
        }
        rule.text(model)
    };
    let compared = patterns.iter().zip(judged).map(|(pattern, judged)| {
        let undecided = judged.undecided.into_iter();
        Compared {
            pattern: pattern.node.text(model),
            proved: judged.proved.into_iter().map(&mut text).collect(),
            undecided: undecided
                .map(|(rule, reason)| Undecided {
                    rule: text(rule),
                    reason,
                })
                .collect(),
        }
    });
    let not_searched = works.pairs.not_searched.iter();
    let not_searched = not_searched.map(|index| patterns[*index].node.text(model));
    let found = Found {
        isa: model.machine.name.clone(),
        versions: Versions::current(),
        limit_seconds: limit.as_secs(),
        compared: compared.collect(),
        cannot_run: works.pairs.left_out.iter().cloned().collect(),
        left_out: left_out.into_iter().collect(),
        never_applied,
        not_searched: not_searched.collect(),
    };
    Ok((found, works))
}

impl Found {
    /// Text that [`Self::read`] understands.
    pub fn save(&self) -> String {
        let text = serde_json::to_string_pretty(self);
        text.expect("it has only texts and numbers") + "\n"
    }

    /// Reads a saved result. `None` if it is of another ISA, of another version of the
    /// specification, the tool or Z3, or of a specification without a version. Then the
    /// search must run again.
    pub fn read(text: &str, isa: &str) -> Result<Option<Self>, String> {
        let found: Self = serde_json::from_str(text).map_err(|error| error.to_string())?;
        let is_current = found.isa == isa && found.versions.allow(&Versions::current());
        Ok(is_current.then_some(found))
    }

    /// Every proved rule.
    pub fn rules(&self) -> impl Iterator<Item = &str> {
        let compared = self.compared.iter();
        compared.flat_map(|compared| compared.proved.iter().map(String::as_str))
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
            let state = match (&proved[..], &undecided[..]) {
                ([], []) if !is_searched => SearchState::NotSearched,
                ([], []) if self.cannot_run.is_empty() => SearchState::NothingFits,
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

/// The operations of a pattern with registers, without their operands. A pattern
/// without a register has no version for any registers.
fn head(pattern: &str) -> Option<&str> {
    let operand = pattern.find(['$', '#'])?;
    pattern.contains('$').then(|| &pattern[..operand])
}

/// A rule file. Everything besides the proved rules is a comment.
impl fmt::Display for Found {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let undecided = || self.compared.iter().flat_map(|c| &c.undecided);
        writeln!(
            f,
            "; What one or two instructions of {} can do. {} rules are proved. {} candidates were \
             not decided, with {} seconds for each.",
            self.isa,
            self.rules().count(),
            undecided().count(),
            self.limit_seconds
        )?;
        if self.never_applied > 0 {
            writeln!(
                f,
                "; {} sequences were not compared, because they apply to none of the constants that \
                 were tried.",
                self.never_applied
            )?;
        }
        for pattern in &self.not_searched {
            writeln!(
                f,
                "; Not searched for sequences, because the time was over: {pattern}"
            )?;
        }
        for reason in self.cannot_run.iter().chain(&self.left_out) {
            writeln!(
                f,
                "; Not compared to the end: {}",
                reason.replace('\n', " ")
            )?;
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
