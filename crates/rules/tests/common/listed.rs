//! Files of rules that are listed with the right answer.
use model::TargetModel;
use prover::{Answer, NEVER};
use rules::{RuleSet, test::Failure};

use super::{LIMIT, RUNS, Target, both};

/// What the prover says about a rule, with the reason.
struct Listed {
    answer: &'static str,
    reason: String,
    /// Whether random inputs show that it is wrong.
    is_found: bool,
}

/// Compares every answer. The comment before each rule is the right one, with a
/// part of the reason if the rule is refused or unsupported. It ends with
/// ` (only the solver)` if random inputs miss that a rule is wrong and `names_missed`
/// is set. Otherwise nobody looks at that.
pub fn check(target: impl Target, text: &str, names_missed: bool) {
    target.with(|model| check_all(model, text, names_missed));
}

fn check_all(model: &TargetModel, text: &str, names_missed: bool) {
    let mut mistakes = vec![];
    for text in text.trim().split("\n\n") {
        let (comment, rule) = text.split_once('\n').expect("a comment and a rule");
        let comment = comment.strip_prefix("; ").expect("a comment");
        let (comment, is_missed) = match comment.strip_suffix(" (only the solver)") {
            Some(comment) => (comment, true),
            None => (comment, false),
        };
        let (expected, part) = comment.split_once(": ").unwrap_or((comment, ""));
        let Listed {
            answer,
            reason,
            is_found,
        } = answer(model, rule);
        if answer != expected || !reason.contains(part) {
            mistakes.push(format!("{answer} instead of {expected}: {reason}\n{rule}"));
        }
        if names_missed && answer == "wrong" && is_found == is_missed {
            mistakes.push(format!("random inputs find it: {is_found}\n{rule}"));
        }
    }
    assert!(mistakes.is_empty(), "{}", mistakes.join("\n\n"));
}

fn answer(model: &TargetModel, text: &str) -> Listed {
    let listed = |answer, reason| Listed {
        answer,
        reason,
        is_found: false,
    };
    let set = match RuleSet::parse(model, text) {
        Ok(set) => set,
        Err(reason) => return listed("refused", reason),
    };
    let [rule] = &set.rules[..] else {
        panic!("one rule at a time: {text}");
    };
    let both = match both(model, rule, RUNS, LIMIT) {
        Ok(both) => both,
        Err(contradiction) => return listed("contradiction", contradiction),
    };
    let (answer, reason) = match both.proved {
        Ok(Answer::Proved) => ("proved", String::new()),
        Ok(Answer::Wrong(example)) => ("wrong", example),
        Ok(Answer::Unknown(open)) => ("unknown", open.reason),
        Ok(Answer::Unsupported(reason)) => ("unsupported", reason),
        Err(error) if error == NEVER => ("never applies", error),
        Err(error) => ("error", error),
    };
    Listed {
        is_found: matches!(both.tested, Err(Failure::Example(_))),
        ..listed(answer, reason)
    }
}
