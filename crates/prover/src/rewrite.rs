//! A rewrite is correct if the replacement does the same as the pattern, and is
//! defined wherever the pattern is.
use std::time::Duration;

use isa_spec::instruction_semantics::{bool_const, equal};
use model::{TargetModel, sequence::Semantics};
use rules::{
    Node, Rule,
    operation::Meaning,
    tree::{Access, Side, Tree},
};

use crate::{
    method::Budget,
    question::{Calculated, Failure, Guarded, Question, Search, implies, same_accesses},
    steps::Help,
};

pub fn prove(
    model: &TargetModel,
    rule: &Rule,
    replacement: &Node,
    help: &Help,
    budget: &Budget,
) -> Result<(), Failure> {
    let semantics = Semantics::new(model);
    let (mut question, pattern) = start(model, &semantics, rule, help)?;
    let replacement = question.describe(replacement, Side::Replacement)?;
    question.read_steps(None)?;

    let parts = vec![
        replacement.has_behavior.clone(),
        implies(&pattern.has_result, replacement.has_result.clone()),
        same_accesses(&pattern.loads, &always(&replacement.loads)),
        same_accesses(&stores(&pattern), &always(&stores(&replacement))),
    ];
    let defined = &pattern.has_result;
    let calculated = match (&pattern.meaning, &replacement.meaning) {
        (Meaning::Value(ours), Meaning::Value(theirs))
        | (Meaning::Store { value: ours, .. }, Meaning::Store { value: theirs, .. })
            if ours.expr_width() == theirs.expr_width() =>
        {
            let same = |ours| Ok(implies(defined, equal(ours, theirs.clone())));
            question.calculated(ours, defined, false, same)?
        }
        // Both have the only label of the pattern.
        (Meaning::Branch(ours), Meaning::Branch(theirs)) => {
            let same = |ours| Ok(equal(ours, theirs.clone()));
            question.calculated(ours, &bool_const(true), true, same)?
        }
        _ => Calculated::never(),
    };
    question.show(None, parts, calculated, defined, budget, |calculate| {
        question.case(calculate)
    })
}

/// Inputs to which a proved rule applies, see [`crate::find_inputs`].
pub fn find(
    model: &TargetModel,
    rule: &Rule,
    count: usize,
    limit: Duration,
) -> Result<Vec<(String, Search)>, Failure> {
    let (semantics, help) = (Semantics::new(model), Help::default());
    let (mut question, pattern) = start(model, &semantics, rule, &help)?;
    question.find_all(None, &pattern.has_result, count, limit, &Question::case)
}

/// The inputs of the pattern, and what it does.
fn start<'q>(
    model: &'q TargetModel<'q>,
    semantics: &'q Semantics<'q>,
    rule: &'q Rule,
    help: &'q Help<'q>,
) -> Result<(Question<'q>, Tree), Failure> {
    let mut question = Question::new(model, semantics, rule, help)?;
    rule.pattern.visit(&mut |node| {
        if let Node::Register(name) = node
            && !question.values.contains_key(name)
        {
            // Rules for the replacement put it in a register, whatever it is.
            let value = question.unknown(32);
            question.values.insert(name.clone(), value);
        }
    });
    let pattern = question.describe(&rule.pattern, Side::Pattern)?;
    // The program never does what is undefined.
    question.assume(pattern.has_behavior.clone());
    Ok((question, pattern))
}

/// Address and size of the store, if it is one.
pub fn stores(tree: &Tree) -> Vec<Access> {
    match &tree.meaning {
        Meaning::Store { address, value } => vec![Access {
            address: address.clone(),
            bytes: value.expr_width().expect("a store has a width") / 8,
        }],
        _ => vec![],
    }
}

fn always(accesses: &[Access]) -> Vec<Guarded> {
    let guarded = accesses.iter().map(|access| Guarded {
        condition: bool_const(true),
        access: access.clone(),
    });
    guarded.collect()
}

#[cfg(test)]
mod tests {
    use rules::{Action, RuleSet};

    use super::*;

    /// The prover refuses it by itself, even if the rule check misses it.
    #[test]
    fn a_branch_does_not_become_a_value() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let text = "rewrite branch\n (branch (eq $a $b) @l)\n (branch (eq $b $a) @l)\n\n\
                    rewrite sum\n (add $a $b)\n (add $b $a)";
        let rules = RuleSet::parse(&model, text).unwrap().rules;
        for (action, is_right) in [(&rules[0].action, true), (&rules[1].action, false)] {
            let rule = Rule {
                action: action.clone(),
                ..rules[0].clone()
            };
            assert_eq!(rules::check(&model, &rule).is_ok(), is_right);
            let Action::Rewrite(replacement) = action else {
                panic!("{action:?}");
            };
            let budget = Budget::new(None, Duration::from_secs(60));
            match prove(&model, &rule, replacement, &Help::default(), &budget) {
                Ok(()) => assert!(is_right, "the prover must refuse a value"),
                Err(failure) => assert!(
                    !is_right && matches!(failure, Failure::Wrong(_)),
                    "{}",
                    failure.text()
                ),
            }
        }
    }
}
