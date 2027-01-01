//! Where the rules of a run come from, and whether its files say the same as its log (Q220 in
//! docs/decisions.md). `vb generate` tells a hand-written rule apart only by its origin in the
//! file with the proofs, so a wrong origin could bring one into a real backend.
use std::collections::BTreeMap;

use model::TargetModel;
use proofs::{Origin, ProofFile};
use rules::RuleSet;

use crate::{
    log::{Event, Line},
    proved::rules_after,
    tools::Call,
};

/// Makes the origin from the name of the run.
pub(crate) type Source = fn(String) -> Origin;

/// How many rules a mismatch names.
const NAMED: usize = 5;

/// Who added the rules whose number is this line. `None` if such a line adds none.
pub(crate) fn source_of(event: &Event) -> Option<Source> {
    match event {
        Event::Called {
            call: Call::SubmitRule(_),
            ..
        } => Some(Origin::Llm),
        Event::Searched(_) => Some(Origin::Search),
        _ => None,
    }
}

/// The error for a rule whose number is no line that adds rules.
pub(crate) fn no_source(number: u64) -> String {
    format!(
        "line {} of the log neither submits rules nor has a search",
        number + 1
    )
}

/// Compares the rule file and the file with the proofs of a selection run with the rules after
/// these lines of its log. Says for each kind of difference which rules have it, and nothing if there is none.
/// Answers and versions are not compared.
///
/// The order of the rules counts too, because it can decide which rule the compiler takes
/// (Q568).
///
/// Nothing is proved here. It is an error if the log itself has a mistake.
pub fn origin_mismatches(
    model: &TargetModel,
    run: &str,
    lines: &[Line],
    rules: &str,
    proofs: &str,
) -> Result<Vec<String>, String> {
    let mut logged = BTreeMap::new();
    let mut order = vec![];
    for rule in rules_after(model, lines)? {
        let line = lines.iter().find(|line| line.number == rule.call);
        let source = line.and_then(|line| source_of(&line.event));
        let source = source.ok_or_else(|| no_source(rule.call))?;
        let set = RuleSet::parse(model, &rule.text)?;
        order.push(rule.name.clone());
        logged.insert(rule.name, (set.rules, source(run.into())));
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
