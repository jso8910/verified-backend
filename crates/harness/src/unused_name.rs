//! Names for rules of a search that come into a run later.
use model::TargetModel;
use rules::{Rule, RuleSet};

/// The name and the text of this rule, with another name if its own is taken.
pub fn with_unused_name(
    model: &TargetModel,
    mut rule: Rule,
    is_taken: impl Fn(&str) -> bool,
) -> Result<(String, String), String> {
    let first = rule.name.clone();
    let mut count = 1;
    while is_taken(&rule.name) {
        count += 1;
        rule.name = format!("{first}.{count}");
    }
    // Exactly as a log is read, because origins are compared as texts.
    let split = RuleSet::split(model, &rule.text(model)).map_err(String::from)?;
    let (text, rule) = split.into_iter().next().ok_or("it found an empty text")?;
    Ok((rule.name, text))
}
