//! The steps that agents submit for their proofs: how they are read, and what answers show of
//! them. Which agent may see the steps of a submission is up to each harness.
use std::collections::{BTreeMap, BTreeSet};

use model::TargetModel;
use prover::StepSettings;
use rules::{
    Rule,
    steps::{self, BUILT_IN},
};
use serde_json::Value;

use crate::{
    log,
    proved::InSteps,
    shared::fitting,
    tools::{BuiltInFact, FactList, ProvedFact},
};

/// The steps for the rules of one submission, by the name of the rule.
pub type AllSteps = BTreeMap<String, InSteps>;

/// In place of steps that an agent must not see, and of what an answer says about them.
pub(crate) const HIDDEN_STEPS: &str =
    "not shown, because it can be about steps of another agent, which you cannot see";

/// The blocks of a submission. Each one is an error if it is for none of these rules, or does
/// not fit its rule.
pub(crate) fn blocks<'a>(
    model: &'a TargetModel,
    text: &str,
    rules: &'a [(String, Rule)],
) -> Result<impl Iterator<Item = Result<steps::Proof, String>> + 'a, String> {
    let blocks = steps::proofs(model, text)?.into_iter();
    Ok(blocks.map(|proof| {
        let explain = |error| in_block(&proof.rule, error);
        let rule = rules.iter().find(|(_, rule)| rule.name == proof.rule);
        let (_, rule) =
            rule.ok_or_else(|| explain("there is no rule with this name in `rules`".into()))?;
        proof.check(model, rule).map_err(explain)?;
        Ok(proof)
    }))
}

/// Blocks for different rules, with what the prover has to know about them.
pub(crate) fn with_settings(blocks: &[steps::Proof], settings: StepSettings) -> AllSteps {
    let steps = blocks.iter().cloned().map(|proof| {
        let name = proof.rule.clone();
        (name, InSteps { proof, settings })
    });
    steps.collect()
}

/// Says which block an error is about.
pub(crate) fn in_block(rule: &str, error: String) -> String {
    format!("the block `proof {rule}`: {error}")
}

/// The facts of these blocks that these proofs of their rules have shown.
pub(crate) fn proved_facts<'a>(
    model: &TargetModel,
    blocks: impl IntoIterator<Item = &'a steps::Proof>,
    proofs: &[log::Proof],
) -> Vec<ProvedFact> {
    let mut proved = vec![];
    for steps in blocks {
        let proofs = proofs.iter().filter(|proof| proof.rule == steps.rule);
        let names: BTreeSet<_> = proofs.flat_map(log::Proof::proved_facts).collect();
        let facts = steps.facts.iter();
        let facts = facts.filter(|fact| names.contains(&*fact.name));
        proved.extend(facts.map(|fact| ProvedFact {
            rule: steps.rule.clone(),
            text: fact.text(model),
        }));
    }
    proved
}

/// The built-in facts, and the first of `seen` that fit into `most` characters, without the
/// same text twice. The caller chooses what the agent may see.
pub(crate) fn fact_list<'a>(seen: impl Iterator<Item = &'a ProvedFact>, most: usize) -> FactList {
    let mut texts = BTreeSet::new();
    let all: Vec<_> = seen.filter(|fact| texts.insert(&fact.text)).collect();
    let count = all.len();
    let proved = fitting(all.into_iter().cloned(), most);
    let built_in = BUILT_IN.map(|fact| BuiltInFact {
        name: fact.name,
        purpose: fact.purpose,
        text: fact.block(),
    });
    FactList {
        built_in: built_in.into(),
        left_out: count - proved.len(),
        proved,
    }
}

/// Takes everything out of the results of these rules that can name a step of them. What stays
/// about them are the parts that come from the rule alone. An example against a rule is one of
/// them, because the evaluator has replayed it on the rule.
pub(crate) fn hide_steps(results: &mut Value, hidden: &BTreeSet<&str>) {
    let results = results.as_array_mut().into_iter().flatten();
    for result in results.filter_map(Value::as_object_mut) {
        let name = result.get("name").and_then(Value::as_str);
        if name.is_some_and(|name| !hidden.contains(name)) {
            continue;
        }
        let problem = result.get_mut("problem").and_then(Value::as_object_mut);
        for (kind, text) in problem.into_iter().flatten() {
            if kind != "wrong" {
                *text = HIDDEN_STEPS.into();
            }
        }
        if let Some(text) = result.get_mut("stack_pointer")
            && !text.is_null()
        {
            *text = HIDDEN_STEPS.into();
        }
    }
}
