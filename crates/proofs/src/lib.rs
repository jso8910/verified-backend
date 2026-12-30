//! Stored proofs: a file beside each rule file says which rules are proved, so that
//! nobody has to prove them again.
//!
//! This decides which rules a backend may use. `docs/prover.md` lists everything
//! that an answer of the prover depends on, and which hash covers it. In doubt, a
//! rule counts as not proved.
mod file;
mod versions;

use std::{collections::BTreeMap, time::Duration};

use model::TargetModel;
use prover::Decision;
use rules::{
    Rule, RuleSet,
    stack_pointer::{StackPointer, is_in_one_step, is_open},
};
use source_hash::Hash;

pub use file::{Answer, Entry, Origin, ProofFile};
pub use prover::Method;
pub use versions::Versions;

/// What `vb generate` accepts besides proved rules of a run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Allowed {
    /// Also rules of which nobody knows where they come from.
    pub hand_written: bool,
    pub unproved: bool,
}

/// What [`prove`] has found out about a rule.
pub struct Proved<'p> {
    pub rule: &'p Rule,
    /// `None` if the stored proof counts, and nothing ran.
    pub decision: Option<Result<Decision, String>>,
    pub entry: &'p Entry,
    /// The stored answer, if it was for exactly the same question, and only one of the
    /// two can be right. The new one is in `decision`, and `entry` has what the file keeps.
    pub contradicts: Option<Answer>,
}

/// The hash of a rule. It is made from the rule in memory, which is what a proof is
/// about, and not from the text of a file.
pub fn rule_hash(model: &TargetModel, rule: &Rule) -> Result<String, String> {
    let text = rule.text(model);
    // So two different rules never have the same text. This also refuses a rule whose
    // answer about the stack pointer is known before anybody has asked, because that
    // changes the question.
    let same = RuleSet::parse(model, &text)?;
    if same.rules != [rule.clone()] {
        return Err(format!(
            "{}: the rule cannot be stored, because its text means another one",
            rule.name
        ));
    }
    let mut hash = Hash::default();
    hash.add(text.as_bytes());
    Ok(hash.text())
}

impl ProofFile {
    /// The entry of a rule, if the rule is proved, and otherwise the reason why not.
    fn proof(
        &self,
        model: &TargetModel,
        versions: &Versions,
        rule: &Rule,
    ) -> Result<&Entry, String> {
        if let Some(change) = self.versions.difference(versions) {
            return Err(format!("{change} since the proof"));
        }
        let mut entries = self.entries.iter();
        let entry = entries.find(|entry| entry.name == rule.name);
        let entry = entry.ok_or("the file has no entry for the rule")?;
        if entry.hash != rule_hash(model, rule)? {
            return Err("the rule has changed since its proof".into());
        }
        match entry.answer {
            Answer::Proved { stack_pointer, .. } => {
                if stack_pointer.is_some() && !is_open(model, rule)? {
                    return Err(
                        "the entry has an answer about the stack pointer, which nobody asks here"
                            .into(),
                    );
                }
                Ok(entry)
            }
            answer => Err(format!("the stored answer is `{}`", answer.word())),
        }
    }

    /// Whether the file says that exactly this rule comes from a run. That does not depend
    /// on the prover.
    fn is_from_run(&self, model: &TargetModel, rule: &Rule) -> Result<bool, String> {
        let hash = rule_hash(model, rule)?;
        let mut entries = self.entries.iter();
        let entry = entries.find(|entry| entry.name == rule.name && entry.hash == hash);
        Ok(entry.is_some_and(|entry| entry.origin != Origin::HandWritten))
    }

    /// Checks that every rule may be used, and writes [`Rule::moves_sp`] into it, which
    /// the generator needs. An error names every refused rule with the reason.
    ///
    /// Rules of more than one run are always an error, whatever is `allowed`.
    ///
    /// The result says which rules only `allowed` lets through. It is for the generated
    /// code, and empty if there are none.
    pub fn allow(
        &self,
        model: &TargetModel,
        versions: &Versions,
        set: &mut RuleSet,
        allowed: Allowed,
    ) -> Result<String, String> {
        self.check_one_run()?;
        let mut refused: BTreeMap<String, Vec<&str>> = BTreeMap::new();
        for entry in &self.entries {
            if set.rules.iter().all(|rule| rule.name != entry.name) && !allowed.unproved {
                let reason = "the rule file has no such rule".into();
                refused.entry(reason).or_default().push(&entry.name);
            }
        }
        let mut answers = vec![];
        let (mut unproved, mut hand_written) = (vec![], vec![]);
        for rule in &set.rules {
            let proof = self.proof(model, versions, rule);
            let answer = match proof {
                Ok(entry) => entry.answer,
                // Nothing else is known, so its result is never put there.
                Err(_) if allowed.unproved => {
                    unproved.push(&*rule.name);
                    Answer::Unknown
                }
                Err(reason) => {
                    refused.entry(reason).or_default().push(&rule.name);
                    continue;
                }
            };
            if !self.is_from_run(model, rule)? {
                hand_written.push(&*rule.name);
            }
            answers.push(moves_sp(model, rule, answer)?);
        }
        if !allowed.hand_written && !hand_written.is_empty() {
            let reason = "not from a run, so using it needs --allow-hand-written";
            refused.insert(reason.into(), hand_written.clone());
        }
        if !refused.is_empty() {
            let reasons = refused.iter();
            let reasons = reasons.map(|(reason, names)| format!("{}: {reason}", names.join(", ")));
            return Err(reasons.collect::<Vec<_>>().join("\n"));
        }
        let notes = [
            ("UNPROVED: nothing has proved these rules", unproved),
            (
                "HAND-WRITTEN: these rules do not come from a run",
                hand_written,
            ),
        ];
        let notes = notes.iter().filter(|(_, names)| !names.is_empty());
        let notes = notes
            .map(|(what, names)| format!("{what}. Use them only in tests: {}\n", names.join(", ")));
        let notes = notes.collect();
        for (rule, answer) in set.rules.iter_mut().zip(answers) {
            rule.moves_sp = Some(answer);
        }
        Ok(notes)
    }
}

/// Whether the compiler may put the result in the stack pointer, after this stored answer.
fn moves_sp(model: &TargetModel, rule: &Rule, answer: Answer) -> Result<StackPointer, String> {
    Ok(match answer {
        // Nobody has to ask.
        _ if is_in_one_step(model, rule) => StackPointer::May,
        Answer::Proved {
            stack_pointer: Some(answer),
            ..
        } => answer,
        _ if is_open(model, rule)? => StackPointer::Unknown,
        // The result can never be there.
        _ => StackPointer::MustNot,
    })
}

/// What to prove, and how.
#[derive(Clone, Copy)]
pub struct Task<'t> {
    pub set: &'t RuleSet,
    /// The proofs so far. A valid one counts, unless all are repeated.
    pub old: Option<&'t ProofFile>,
    pub again: bool,
    /// Of new rules. One that has not changed keeps its own.
    pub origin: &'t Origin,
    /// For the solver and one question.
    pub limit: Duration,
}

/// Proves the rules that have no valid proof. Calls `report` after each rule. It is an
/// error if the rules, or those in the old file, come from more than one run.
///
/// Whoever saves the result must do so as a whole, with [`ProofFile::save`].
pub fn prove(
    model: &TargetModel,
    versions: Versions,
    task: Task,
    mut report: impl FnMut(Proved),
) -> Result<ProofFile, String> {
    let Task {
        set,
        old,
        again,
        origin,
        limit,
    } = task;
    let mut rules = vec![];
    for rule in &set.rules {
        let hash = rule_hash(model, rule)?;
        let mut known = old.iter().flat_map(|old| &old.entries);
        let known = known.find(|entry| entry.name == rule.name && entry.hash == hash);
        let origin = known.map_or(origin, |known| &known.origin);
        rules.push((rule, hash, known, origin));
    }
    // Before the proofs, which can take long.
    old.map_or(Ok(()), ProofFile::check_one_run)?;
    Origin::check_one_run(rules.iter().map(|(.., origin)| *origin))?;

    let mut entries = vec![];
    for (rule, hash, known, origin) in rules {
        let is_current = old.is_some_and(|old| old.versions == versions);
        if let Some(known) = known
            && old.is_some_and(|old| old.proof(model, &versions, rule).is_ok())
            && known.answer.is_complete(is_open(model, rule)?)
            && !again
        {
            report(Proved {
                rule,
                decision: None,
                entry: known,
                contradicts: None,
            });
            entries.push(known.clone());
            continue;
        }
        let decision = prover::decide(model, rule, None, limit);
        let answer = Answer::new(&decision).map_err(|error| format!("{}: {error}", rule.name))?;
        let stored = known.filter(|_| is_current).map(|known| known.answer);
        let entry = Entry {
            name: rule.name.clone(),
            hash,
            answer: Answer::kept(stored, answer),
            origin: origin.clone(),
        };
        report(Proved {
            rule,
            decision: Some(decision),
            entry: &entry,
            contradicts: stored.filter(|stored| stored.contradicts(answer)),
        });
        entries.push(entry);
    }
    Ok(ProofFile { versions, entries })
}
