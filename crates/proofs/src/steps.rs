//! The steps of an agent below the line of a rule.
use std::{collections::HashMap, fmt, time::Duration};

use model::TargetModel;
use prover::{Decision, StepSettings, Times};
use rules::{Rule, steps};

#[cfg(test)]
mod tests;

/// Lines as in a `proof RULE` block, always in the notation of [`steps::Proof::text`].
/// Whoever reads a file knows no names of registers yet, so only [`Self::proof`] checks that.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Steps(pub(crate) String);

impl fmt::Display for Steps {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Steps {
    /// The steps of a proof that has worked, with the `facts` of [`prover::decide_in_steps`].
    /// A fact for which nobody chose a method gets the one that has worked. A step in between
    /// without one stays so: it gets the methods of the rule, and so does its repetition.
    pub fn new(
        model: &TargetModel,
        rule: &Rule,
        proof: &steps::Proof,
        facts: &[(String, Times)],
    ) -> Result<Self, String> {
        let mut proof = proof.clone();
        let times: HashMap<_, _> = facts.iter().map(|(name, times)| (&**name, times)).collect();
        for fact in &mut proof.facts {
            let used = times.get(&*fact.name).and_then(|times| times.method());
            fact.method = fact.method.or(used);
        }
        let text = proof.text(model);
        let (_, lines) = text.split_once('\n').expect("the first line has an end");
        let new = Self(lines.into());
        // So two different proofs never have the same text. This is a second check: nobody knows
        // a proof whose text means another one, so no test reaches this error.
        match new.proof(model, rule)? == proof {
            true => Ok(new),
            false => Err(format!(
                "{}: the steps cannot be stored, because their text means others",
                rule.name
            )),
        }
    }

    /// Reads lines that [`Self::new`] has written for this rule, as [`Self::proof`] does.
    pub fn read(model: &TargetModel, rule: &Rule, lines: &str) -> Result<steps::Proof, String> {
        Self(lines.into()).proof(model, rule)
    }

    /// Reads them. It is an error if they are not as [`Self::new`] writes them for this rule.
    /// The lines in an error count from the line of the rule.
    pub fn proof(&self, model: &TargetModel, rule: &Rule) -> Result<steps::Proof, String> {
        let text = format!("proof {}\n{}", rule.name, self.0);
        let read = || {
            let mut proofs = steps::proofs(model, &text)?;
            let (Some(proof), []) = (proofs.pop(), &proofs[..]) else {
                return Err("they are not for one rule".into());
            };
            proof.check(model, rule)?;
            if let Some(fact) = proof.facts.iter().find(|fact| fact.method.is_none()) {
                return Err(format!(
                    "the fact `{}` does not say how it is proved",
                    fact.name
                ));
            }
            match proof.text(model) == text {
                true => Ok(proof),
                false => Err("they are not as `vb prove` writes them".to_owned()),
            }
        };
        read().map_err(|error| format!("the stored steps cannot be used: {error}"))
    }

    /// Repeats the proof, with everything that [`prover::decide_each`] does.
    pub(crate) fn repeat(
        &self,
        model: &TargetModel,
        rule: &Rule,
        settings: StepSettings,
        limit: Duration,
    ) -> Result<Decision, String> {
        let proof = self.proof(model, rule)?;
        let decided = prover::decide_in_steps(model, rule, &proof, settings, limit);
        decided.map(|(decision, _)| decision)
    }
}
