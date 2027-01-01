//! Where the rules of a run or an optimization come from, and whether its files say the same as
//! its log (Q220 in docs/decisions.md). `vb generate` tells a hand-written rule apart only by its
//! origin in the file with the proofs, so a wrong origin could bring one into a real backend.
use std::{
    borrow::Cow,
    collections::{BTreeMap, btree_map::Entry},
};

use model::TargetModel;
use proofs::{Origin, ProofFile};
use rules::RuleSet;

use crate::{
    log::{Event, Line, Optimizes, StartRule},
    proved::{Logged, rules_after},
    tools::Call,
};

/// Who added rules.
#[derive(Clone, Debug)]
pub(crate) enum Source {
    Llm,
    Search,
    /// The later part of a run with this name, see [`Event::BetterRules`].
    Part(String),
}

impl Source {
    /// The origin in the log with this name, which is that of the run or `RUN/NAME`.
    pub fn origin(&self, name: &str) -> Origin {
        match self {
            Self::Llm => Origin::Llm(name.into()),
            Self::Search => Origin::Search(name.into()),
            Self::Part(part) => Origin::Search(full_name(name, part)),
        }
    }
}

/// How many rules a mismatch names.
const NAMED: usize = 5;

/// Which harness wrote a log. Other lines add rules in each of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LogOf {
    Run,
    Optimization,
}

/// Who added the rules of a change that names this line. `None` if such a line adds none.
pub(crate) fn source_of(event: &Event, log: LogOf) -> Option<Source> {
    match (log, event) {
        (
            LogOf::Run,
            Event::Called {
                call: Call::SubmitRule(_),
                ..
            },
        )
        | (
            LogOf::Optimization,
            Event::Called {
                call: Call::Accept(_),
                ..
            },
        ) => Some(Source::Llm),
        (LogOf::Run, Event::Searched(_)) => Some(Source::Search),
        (LogOf::Run, Event::BetterRules(better)) => Some(Source::Part(better.part.clone())),
        _ => None,
    }
}

/// The error for a rule whose line adds none.
pub(crate) fn no_source(number: u64, log: LogOf) -> String {
    let what = match log {
        LogOf::Run => "neither submits rules nor has a search",
        LogOf::Optimization => "accepts no submission",
    };
    format!("line {} of the log {what}", number + 1)
}

/// The name of an optimization, or of a later part of a run, in origins, and for everybody outside of its run.
pub fn full_name(run: &str, optimization: &str) -> String {
    format!("{run}/{optimization}")
}

/// Gives the log of a run, or the one of its optimization with this name.
pub type ReadLog<'l> = dyn Fn(Option<&str>) -> Result<Cow<'l, [Line]>, String> + 'l;

/// The text of each rule that a change in a log added, with the line that it names, and who
/// added it, if that line says so.
type Added = BTreeMap<(u64, String), Option<Source>>;

/// The logs that the start of an optimization names, each read once: both they and the start
/// can have thousands of rules.
struct StartLogs<'s, 'l> {
    read: &'s ReadLog<'l>,
    run: &'s str,
    /// The next optimization of the chain of starts. Only those in the chain count (Q452).
    next: Option<String>,
    added: BTreeMap<Option<String>, Added>,
}

impl StartLogs<'_, '_> {
    fn added(&mut self, model: &TargetModel, wanted: Option<&str>) -> Result<&Added, String> {
        let key = wanted.map(str::to_owned);
        while !self.added.contains_key(&key) {
            let name = match wanted {
                None => None,
                Some(wanted) => Some(self.next.take().ok_or_else(|| {
                    format!("the log names no start from the optimization {wanted}")
                })?),
            };
            let lines = (self.read)(name.as_deref())?;
            if let Some(name) = &name {
                let first = match lines.first().map(|line| &line.event) {
                    Some(Event::Optimizes(first)) if first.run == self.run => first,
                    _ => return Err(format!("{name} is no optimization of {}", self.run)),
                };
                self.next.clone_from(&first.from);
            }
            let added = added_rules(model, name.as_deref(), &lines);
            match self.added.entry(name) {
                Entry::Vacant(place) => _ = place.insert(added),
                Entry::Occupied(_) => return Err("an optimization starts from itself".into()),
            }
        }
        Ok(&self.added[&key])
    }
}

/// Who added each rule that the optimization `name` starts with, in their order. `first` is its
/// first line, and `read` gives the other logs.
///
/// It is an error if it does not begin with rules of its own run: each one must be in the
/// change that it names, in the log of the run or of an earlier optimization. It is not, for
/// example, if somebody made the run again under the same name. Those rules can have been
/// replaced later, so the end of a log does not count.
pub(crate) fn start_origins(
    model: &TargetModel,
    name: &str,
    (line, first): (u64, &Optimizes),
    read: &ReadLog,
) -> Result<Vec<Origin>, String> {
    let run = &first.run;
    let mut logs = StartLogs {
        read,
        run,
        next: first.from.clone(),
        // Its changes come after its start, so only the rule that it has searched counts.
        added: BTreeMap::from([(Some(name.to_owned()), searched_rule(name, line, first))]),
    };
    let origins = first.rules.iter().map(|rule| {
        let StartRule {
            text,
            line,
            optimization,
        } = rule;
        let log = optimization.as_ref().map_or_else(
            || format!("the run {run}"),
            |name| format!("the optimization {name}"),
        );
        let added = logs.added(model, optimization.as_deref())?;
        let source = added.get(&(*line, text.clone())).ok_or_else(|| {
            format!(
                "this rule is not in line {} of {log}, where it should be from. Perhaps the log \
                 is another one now: {text}",
                line + 1
            )
        })?;
        let (of, full) = match optimization {
            Some(name) => (LogOf::Optimization, full_name(run, name)),
            None => (LogOf::Run, run.clone()),
        };
        let source = source.as_ref();
        let source = source.ok_or_else(|| format!("{log}: {}: {text}", no_source(*line, of)))?;
        Ok(source.origin(&full))
    });
    origins.collect()
}

/// The rules that changes in the log of the optimization `name`, or of a run, have added. A text
/// that nobody can read has no rules.
fn added_rules(model: &TargetModel, name: Option<&str>, lines: &[Line]) -> Added {
    let log = name.map_or(LogOf::Run, |_| LogOf::Optimization);
    let mut all = match (name, lines.first()) {
        (
            Some(name),
            Some(Line {
                number,
                event: Event::Optimizes(first),
                ..
            }),
        ) => searched_rule(name, *number, first),
        _ => Added::new(),
    };
    let sources = sources_in(lines, log);
    for line in lines {
        if let Event::Changed(change) = &line.event {
            let call = change.call();
            let rules = change.added().iter();
            let rules = rules.flat_map(|text| RuleSet::split(model, text).unwrap_or_default());
            all.extend(rules.map(|(text, _)| ((call, text), sources.get(&call).cloned())));
        }
    }
    all
}

/// The lines of a log that add rules.
fn sources_in(lines: &[Line], log: LogOf) -> BTreeMap<u64, Source> {
    let sources = lines.iter().filter_map(|line| {
        let source = source_of(&line.event, log)?;
        Some((line.number, source))
    });
    sources.collect()
}

/// The rule that the start of this optimization has searched for, if it has (Q569). If another
/// one did it, that has its own log.
fn searched_rule(name: &str, line: u64, first: &Optimizes) -> Added {
    let again = first.searched_again.iter();
    let again = again.filter(|again| again.optimization == name);
    again
        .map(|again| ((line, again.new.clone()), Some(Source::Search)))
        .collect()
}

/// Which harness wrote this log of `RUN` or `RUN/NAME`, and who added the rules that an
/// optimization starts with, by their text. The inner error says why nobody knows it.
fn start_in<'a>(
    model: &TargetModel,
    name: &str,
    lines: &'a [Line],
    read: &ReadLog,
) -> Result<(LogOf, Result<BTreeMap<&'a str, Origin>, String>), String> {
    match (name.split_once('/'), lines.first()) {
        (None, _) => Ok((LogOf::Run, Ok(BTreeMap::new()))),
        (
            Some((run, part)),
            Some(Line {
                number,
                event: Event::Optimizes(first),
                ..
            }),
        ) if first.run == run => {
            let origins = start_origins(model, part, (*number, first), read);
            let texts = first.rules.iter().map(|rule| &*rule.text);
            let origins = origins.map(|origins| texts.zip(origins).collect());
            Ok((LogOf::Optimization, origins))
        }
        _ => Err(format!("this is not the log of the optimization {name}")),
    }
}

/// The rules at the end of a log, each with its origin. `log` and `start` are from [`start_in`].
fn logged_origins(
    model: &TargetModel,
    name: &str,
    lines: &[Line],
    (log, start): (LogOf, &BTreeMap<&str, Origin>),
) -> Result<Vec<(Logged, Origin)>, String> {
    let sources = sources_in(lines, log);
    let rules = rules_after(model, lines)?.into_iter().map(|rule| {
        let origin = match log {
            // No accepted change has this number.
            LogOf::Optimization if rule.number == 0 => start.get(&*rule.text).cloned(),
            _ => sources.get(&rule.call).map(|source| source.origin(name)),
        };
        let origin = origin.ok_or_else(|| no_source(rule.call, log))?;
        Ok((rule, origin))
    });
    rules.collect()
}

/// Compares the rule file and the file with the proofs of a run `RUN` or an optimization
/// `RUN/NAME` with the rules after these lines of its log. Says for each kind of difference
/// which rules have it, and nothing if there is none. Answers and versions are not compared.
/// `read` gives the logs that the start of an optimization names.
///
/// The order of the rules counts too, because it can decide which rule the compiler takes
/// (Q568).
///
/// Nothing is proved here. It is an error if the log itself has a mistake. If nobody knows who
/// added the first rules of an optimization, that is a difference.
pub fn origin_mismatches(
    model: &TargetModel,
    name: &str,
    lines: &[Line],
    rules: &str,
    proofs: &str,
    read: &ReadLog,
) -> Result<Vec<String>, String> {
    let (log, start) = start_in(model, name, lines, read)?;
    let start = match start {
        Ok(start) => start,
        Err(error) => {
            return Ok(vec![format!(
                "nobody knows where the rules at the start are from: {error}"
            )]);
        }
    };
    let mut logged = BTreeMap::new();
    let mut order = vec![];
    for (rule, origin) in logged_origins(model, name, lines, (log, &start))? {
        let set = RuleSet::parse(model, &rule.text)?;
        order.push(rule.name.clone());
        logged.insert(rule.name, (set.rules, origin));
    }
    let set = match RuleSet::parse(model, rules) {
        Ok(set) => set,
        Err(error) => return Ok(vec![format!("the rule file cannot be read: {error}")]),
    };
    let file = match ProofFile::read(proofs) {
        Ok(file) => file,
        Err(error) => {
            let what = format!("the file with the proofs cannot be read: {error}");
            return Ok(vec![what]);
        }
    };
    let is_in_file = |name: &str| set.rules.iter().any(|rule| rule.name == name);

    let mut found: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for entry in &file.entries {
        if !is_in_file(&entry.name) {
            let what = "only the file with the proofs has these rules, and not the rule file";
            found.entry(what.into()).or_default().push(&entry.name);
        }
    }
    for rule in &set.rules {
        // The hash in the entry says that its origin is about exactly this rule.
        let what = match (logged.get(&rule.name), file.entry(model, rule)?) {
            (None, _) => "the log does not have these rules".into(),
            (Some((same, _)), _) if *same != [rule.clone()] => {
                "the log has other rules with these names".into()
            }
            (Some(_), None) => {
                "the file with the proofs does not have exactly these rules".to_owned()
            }
            (Some((_, origin)), Some(entry)) if entry.origin != *origin => format!(
                "the file with the proofs says `{}`, and the log says `{origin}`",
                entry.origin
            ),
            _ => continue,
        };
        found.entry(what).or_default().push(&rule.name);
    }
    for name in logged.keys().filter(|name| !is_in_file(name)) {
        let what = "the rule file lacks these rules of the log";
        found.entry(what.into()).or_default().push(name);
    }
    if found.is_empty() && !set.rules.iter().map(|rule| &rule.name).eq(&order) {
        return Ok(vec![
            "the rule file has the rules of the log in another order".into(),
        ]);
    }
    let found = found.into_iter().map(|(what, names)| {
        let first = names[..names.len().min(NAMED)].join("`, `");
        let others = match names.len().saturating_sub(NAMED) {
            0 => String::new(),
            others => format!(" and {others} more"),
        };
        format!("{what}: `{first}`{others}")
    });
    Ok(found.collect())
}
