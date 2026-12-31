//! A finished run of the selection harness, for the tests of what starts from one.
use std::{fs, path::Path};

use harness::{Run, Settings};
use model::TargetModel;
use rules::RuleSet;
use serde_json::json;

use super::{common::versions, hand_written};

/// Lets one agent submit the hand-written rules of `toymin`, which are all required ones. The
/// rules are in the folder `rules` afterwards.
pub fn finish(model: &'static TargetModel<'static>, folder: &Path, run: &str, settings: Settings) {
    let run = Run::start(model, folder, run, settings).unwrap();
    let list = run.work_list().unwrap();
    let entries: Vec<_> = list.entries.iter().map(|e| e.name.clone()).collect();
    run.assign("a", &entries).unwrap();
    let text = fs::read_to_string(hand_written::rule_file("toymin")).unwrap();
    // The others are only for tests of the compiler.
    let rules = RuleSet::split(model, &text).unwrap();
    let rules = rules
        .iter()
        .take_while(|(_, rule)| rule.name != "select_masked");
    let rules: Vec<_> = rules.map(|(text, _)| text.as_str()).collect();
    let arguments = json!({ "rules": rules.join("\n\n") });
    let answer = run.call_json("a", "submit_rule", &arguments).unwrap();
    let answer = serde_json::to_value(answer).unwrap();
    assert_eq!(answer["is_done"], true, "{answer}");
    let missing = run.finish(&folder.join("rules"), &versions(model));
    assert_eq!(missing, Ok(vec![]));
}
