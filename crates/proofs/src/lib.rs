//! Stored proofs: a file beside each rule file says which rules are proved, so that
//! nobody has to prove them again.
//!
//! This decides which rules a backend may use. `docs/prover.md` lists everything
//! that an answer of the prover depends on, and which hash covers it. In doubt, a
//! rule counts as not proved.
mod file;
mod steps;
mod versions;

use std::{
    collections::BTreeMap,
    fs::{self, File},
    io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    time::Duration,
};

use model::TargetModel;
use prover::{Decision, StepSettings};
use rules::{
    Rule, RuleSet,
    stack_pointer::{StackPointer, is_in_one_step, is_open},
    test::About,
};
use source_hash::Hash;

pub use file::{Answer, Entry, Origin, ProofFile, Way};
pub use prover::Method;
pub use steps::Steps;
pub use versions::Versions;

/// What `vb generate` accepts besides proved rules of a run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Allowed {
    /// Also rules of which nobody knows where they come from.
    pub hand_written: bool,
    pub unproved: bool,
}

/// How the line of [`ProofFile::allow`] about rules without a valid proof begins.
pub const UNPROVED: &str = "UNPROVED: nothing has proved these rules";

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

/// Why the answers of one run about a rule cannot all be right, if the random tester or the
/// evaluator and the solver contradict each other.
pub fn contradiction_in(decision: &Result<Decision, String>) -> Option<&str> {
    match decision {
        Ok(decision) => decision.stack_pointer_contradiction(),
        Err(error) => prover::is_contradiction(error).then_some(error),
    }
}

/// The hash of a rule and the steps of its proof, if it has some. It is made from the rule in
/// memory, which is what a proof is about, and not from the text of a file.
pub fn rule_hash(
    model: &TargetModel,
    rule: &Rule,
    steps: Option<&Steps>,
) -> Result<String, String> {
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
    Ok(hash_of(&text, steps))
}

fn hash_of(rule: &str, steps: Option<&Steps>) -> String {
    let mut hash = Hash::default();
    hash.add(rule.as_bytes());
    if let Some(Steps(lines)) = steps {
        hash.add(lines.as_bytes());
    }
    hash.text()
}

/// Lets only one program change the proofs beside a rule file, until this is dropped.
/// Otherwise the last one would replace what another one has stored, which could be a
/// contradiction. Whoever changes them needs it before reading them.
pub struct Lock {
    rules: PathBuf,
    /// Stays open, so no new file can get its number in [`Lock::is_current`].
    file: File,
}

impl Lock {
    /// Does not wait, because a `vb prove` can take long.
    pub fn of(rules: &Path) -> Result<Self, String> {
        let file = File::open(rules).map_err(|error| format!("{}: {error}", rules.display()))?;
        file.try_lock().map_err(|error| {
            let rules = rules.display();
            format!("another `vb prove` may be at work on {rules}: {error}")
        })?;
        Ok(Self {
            rules: rules.into(),
            file,
        })
    }

    /// Whether the rule file is still the one that is locked, and not another one with the same
    /// name, also if that has the same text: the lock says nothing about its proofs.
    fn is_current(&self) -> io::Result<bool> {
        let number = |file: fs::Metadata| (file.dev(), file.ino());
        match fs::metadata(&self.rules) {
            Ok(now) => Ok(number(now) == number(self.file.metadata()?)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// For the proofs beside the locked rule file, in the file `path`. `old` is what the caller
    /// has read there after it got the lock, or `None` if there was no file.
    pub fn saver(&self, path: &Path, old: Option<&ProofFile>) -> Saver<'_> {
        Saver {
            lock: self,
            path: path.into(),
            // `ProofFile::read` refuses a file with any other text.
            last: old.map(ToString::to_string),
        }
    }
}

/// Saves proofs beside a locked rule file, as [`ProofFile::save`] does. See [`Lock::saver`].
pub struct Saver<'l> {
    lock: &'l Lock,
    path: PathBuf,
    /// The text of the file with the proofs when this program read or saved it last.
    last: Option<String>,
}

impl Saver<'_> {
    /// It is an error if somebody has replaced the rule file, as a run does with its whole
    /// folder, or changed the file with the proofs. Git and rsync replace only files that
    /// differ, so the rule file can stay. The new proofs can have a contradiction that must
    /// not get lost.
    ///
    /// One gap stays open: if somebody replaces the files in the very short time between the
    /// check and the end of the saving, this replaces their proofs.
    pub fn save(&mut self, proofs: &ProofFile) -> Result<(), String> {
        let path = self.path.display();
        let explain = |error: io::Error| format!("cannot write {path}: {error}");
        let replaced = if !self.lock.is_current().map_err(explain)? {
            &self.lock.rules
        } else if !self.is_last().map_err(explain)? {
            &self.path
        } else {
            proofs.save(&self.path).map_err(explain)?;
            self.last = Some(proofs.to_string());
            return Ok(());
        };
        Err(format!(
            "somebody has replaced or removed {} since this `vb prove` began, so it has not \
             saved its answers in {path}. Call `vb prove` again",
            replaced.display()
        ))
    }

    /// Whether the file with the proofs still has the text of the last time.
    fn is_last(&self) -> io::Result<bool> {
        let last = self.last.as_ref().map(String::as_bytes);
        match fs::read(&self.path) {
            Ok(now) => Ok(last == Some(&now)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(last.is_none()),
            Err(error) => Err(error),
        }
    }
}

/// Closing the file is not enough: a process that another thread starts at that moment can
/// still have it open.
impl Drop for Lock {
    fn drop(&mut self) {
        // If this fails, the lock ends as soon as nobody has the file open any more.
        let _ = self.file.unlock();
    }
}

/// Changes the saved file at once if a run finds that two answers about some of its rules
/// contradict each other, with the same result as [`prove`]: `wrong`, or `not-sp` for the
/// question about the stack pointer, and then the proof stays. After that, `vb prove` fails,
/// and `vb generate` refuses a rule that is `wrong`.
///
/// Everything else stays, also the first line: the other answers are still from there.
/// The name of a rule and the names of its values do not count (Q606): each entry about the same
/// rule changes. An entry has only a hash, so the rules are from the rule file beside it.
/// Returns the names of the rules that the file does not have.
/// It is an error if another program has the [`Lock`] of the rule file, or if that has no rules
/// that can be read. Then the entries whose rule has the same names of values change all the same.
pub fn store_contradictions(
    path: &Path,
    model: &TargetModel,
    all: &[(Rule, About)],
) -> Result<Vec<String>, String> {
    let explain = |error: String| format!("{}: {error}", path.display());
    let rule_file = path.with_extension("rules");
    let _lock = Lock::of(&rule_file).map_err(explain)?;
    let text = fs::read_to_string(path).map_err(|error| explain(error.to_string()))?;
    let mut file = ProofFile::read(&text).map_err(explain)?;
    let rules = fs::read_to_string(&rule_file).map_err(|error| error.to_string());
    let rules = rules.and_then(|rules| RuleSet::parse(model, &rules));
    let known = rules.as_ref().map_or(&[][..], |set| &set.rules);
    let known = known.iter().map(|rule| {
        let text_and_rule = (rule.text(model), rule.without_names());
        (&*rule.name, text_and_rule)
    });
    let known: BTreeMap<_, _> = known.collect();
    let mut missing = vec![];
    for (rule, about) in all {
        // Only for its check, which does not depend on the name.
        rule_hash(model, rule, None)?;
        let same = rule.without_names();
        let mut is_there = false;
        for entry in &mut file.entries {
            let name = entry.name.clone();
            let renamed = Rule {
                name,
                ..rule.clone()
            };
            let is_about = |text: &str| entry.hash == hash_of(text, entry.steps.as_ref());
            let other = known.get(&*entry.name).filter(|(_, rule)| *rule == same);
            if !is_about(&renamed.text(model)) && !other.is_some_and(|(text, _)| is_about(text)) {
                continue;
            }
            is_there = true;
            let new = match about {
                About::Rule => Answer::Wrong,
                About::StackPointer => entry.answer.with_not_sp(),
            };
            entry.answer = Answer::kept(Some(entry.answer), new);
            entry.contradicted = true;
        }
        if !is_there {
            missing.push(rule.name.clone());
        }
    }
    if file.to_string() != text {
        file.save(path)
            .map_err(|error| explain(error.to_string()))?;
    }
    // Only now, because everything else is possible without them.
    rules.map_err(|error| format!("{}: {error}", rule_file.display()))?;
    Ok(missing)
}

impl ProofFile {
    /// The entries with steps whose rule is gone, for example because it has another name now.
    /// The result of [`prove`] does not have them, so somebody must hear of it.
    pub fn lost_steps<'f>(
        &'f self,
        set: &'f RuleSet,
    ) -> impl Iterator<Item = (&'f Entry, &'f Steps)> {
        let entries = self.entries.iter();
        let entries = entries.filter(|entry| set.rules.iter().all(|rule| rule.name != entry.name));
        entries.filter_map(|entry| Some((entry, entry.steps.as_ref()?)))
    }

    /// Changes the answer about one rule. All others stay.
    fn replace(&mut self, entry: Entry) {
        let mut entries = self.entries.iter_mut();
        match entries.find(|other| other.name == entry.name) {
            Some(old) => *old = entry,
            None => self.entries.push(entry),
        }
    }

    /// The entry of exactly this rule, whatever its answer is.
    pub fn entry(&self, model: &TargetModel, rule: &Rule) -> Result<Option<&Entry>, String> {
        let mut entries = self.entries.iter();
        let Some(entry) = entries.find(|entry| entry.name == rule.name) else {
            return Ok(None);
        };
        let hash = rule_hash(model, rule, entry.steps.as_ref())?;
        Ok((entry.hash == hash).then_some(entry))
    }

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
        entry.check_steps()?;
        if entry.hash != rule_hash(model, rule, entry.steps.as_ref())? {
            return Err(match entry.steps {
                None => "the rule has changed since its proof".into(),
                Some(_) => "the rule or its steps have changed since its proof".into(),
            });
        }
        if let Some(steps) = &entry.steps {
            steps.proof(model, rule)?;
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
        let entry = self.entry(model, rule)?;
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
            (UNPROVED, unproved),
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
/// Whoever saves the result must do so as a whole, with [`Saver::save`]. `save_now` gets
/// a file that must be saved the same way at once, after each contradiction: the old file,
/// where only the rules with a contradiction have a new answer. So nothing hides it if the
/// run stops before its end. That needs an old file which is not out of date. Without one,
/// no answer counts, and the next run asks about every rule again.
///
/// It is also an error if a rule and its question about the stack pointer are proved in
/// different ways. Then no new proof is stored. But `save_now` first gets a file without the
/// old proofs of the rules that were asked again before and had no proof this time, and with
/// `sp-unknown` in place of `sp` where only the question about the stack pointer had no answer.
///
/// A rule that was proved in steps is proved again with the same ones. They stay in the file
/// if there is no proof this time, so that the next run can try them again. A rule that has
/// changed is tried with its old steps too, but no old answer counts for it. If a rule is gone,
/// its steps are too, see [`ProofFile::lost_steps`].
pub fn prove(
    model: &TargetModel,
    versions: Versions,
    task: Task,
    save_now: impl FnMut(&ProofFile) -> Result<(), String>,
    report: impl FnMut(Proved),
) -> Result<ProofFile, String> {
    let ask = |rule: &Rule, steps: Option<&Steps>| match steps {
        None => prover::decide_each(model, rule, None, task.limit),
        Some(steps) => steps.repeat(model, rule, StepSettings::default(), task.limit),
    };
    prove_with(model, versions, task, ask, save_now, report)
}

/// The tests have other answers than those of the prover.
fn prove_with(
    model: &TargetModel,
    versions: Versions,
    task: Task,
    ask: impl Fn(&Rule, Option<&Steps>) -> Result<Decision, String>,
    mut save_now: impl FnMut(&ProofFile) -> Result<(), String>,
    mut report: impl FnMut(Proved),
) -> Result<ProofFile, String> {
    let Task {
        set,
        old,
        again,
        origin,
        limit: _,
    } = task;
    let mut rules = vec![];
    for rule in &set.rules {
        let known = old.map_or(Ok(None), |old| old.entry(model, rule))?;
        // Also if the rule has changed. They only help, because the claim comes from the rule.
        let mut entries = old.iter().flat_map(|old| &old.entries);
        let named = entries.find(|entry| entry.name == rule.name);
        let steps = named.and_then(|named| named.steps.as_ref());
        let hash = rule_hash(model, rule, steps)?;
        let origin = known.map_or(origin, |known| &known.origin);
        rules.push((rule, hash, known, steps, origin));
    }
    // Before the proofs, which can take long.
    old.map_or(Ok(()), ProofFile::check_one_run)?;
    Origin::check_one_run(rules.iter().map(|(.., origin)| *origin))?;

    let mut entries = vec![];
    // Entries for the saved file: the old proof counted, and all or a part of it is gone.
    let mut forgotten = vec![];
    let is_current = old.is_some_and(|old| old.versions == versions);
    let mut saved = old.filter(|_| is_current).cloned();
    for (rule, hash, known, steps, origin) in rules {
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
        let decision = ask(rule, steps);
        let failed = |error| format!("{}: {error}", rule.name);
        let answer = Answer::in_one_way(&decision, steps).map_err(failed)?;
        let ways = Answer::check_ways(&decision, steps).map_err(failed);
        // Otherwise, a rule of a run that ended for good could be used again.
        let current = known.filter(|known| is_current || known.stays_contradicted());
        let stored = current.map(|known| known.answer);
        let contradicts = stored.filter(|stored| stored.contradicts(answer));
        let is_contradiction = contradicts.is_some() || contradiction_in(&decision).is_some();
        let entry = Entry {
            name: rule.name.clone(),
            hash,
            answer: Answer::kept(stored, answer),
            steps: steps.cloned(),
            contradicted: is_contradiction || current.is_some_and(|known| known.contradicted),
            origin: origin.clone(),
        };
        let result = match &mut saved {
            Some(saved) if is_contradiction => {
                saved.replace(entry.clone());
                save_now(saved)
            }
            _ => Ok(()),
        };
        // Also if the file cannot be saved, because then nothing else says it.
        report(Proved {
            rule,
            decision: Some(decision),
            entry: &entry,
            contradicts,
        });
        result?;
        // Only now, because this rule may have a contradiction too.
        if let Err(error) = ways {
            if let Some(saved) = &mut saved
                && !forgotten.is_empty()
            {
                forgotten.into_iter().for_each(|entry| saved.replace(entry));
                save_now(saved).map_err(|not_saved| format!("{error}\n{not_saved}"))?;
            }
            return Err(error);
        }
        let is_proof = |answer| matches!(answer, Answer::Proved { .. });
        // A contradiction is saved already.
        if let Some(known) = current
            && is_proof(known.answer)
            && !is_contradiction
        {
            if !is_proof(entry.answer) {
                forgotten.push(entry.clone());
            } else if let Some(answer) = known.answer.without_may(entry.answer) {
                forgotten.push(Entry {
                    answer,
                    ..known.clone()
                });
            }
        }
        entries.push(entry);
    }
    Ok(ProofFile { versions, entries })
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use prover::{Answer as Said, Times};
    use toy_isas::toymixed;

    use super::*;

    /// Somebody has to ask about the stack pointer only for the second one.
    const RULES: &str = "\
select sum
  (add $a $b)
  ADD rd=$dst rs1=$a rs2=$b

select may
  (add sp #c) -> sp
  if c == 32
  ADDI rd=sp rs1=sp imm=16
  ADDI rd=sp rs1=sp imm=16

select last
  (add (add $a $b) $c)
  ADD rd=$t rs1=$a rs2=$b
  ADD rd=$dst rs1=$t rs2=$c
";

    /// An answer that the prover never gives about these rules.
    type Given = fn() -> Result<Decision, String>;

    fn times(method: Method) -> Times {
        let time = Some(Duration::from_secs(1));
        let (bits, whole_numbers) = match method {
            Method::Bits => (time, None),
            Method::WholeNumbers => (None, time),
        };
        Times {
            bits,
            whole_numbers,
        }
    }

    fn decision(answer: Said, stack_pointer: Option<Result<Said, String>>) -> Decision {
        Decision {
            tested: Ok(rules::test::Inputs::default()),
            answer,
            times: times(Method::Bits),
            stack_pointer: stack_pointer
                .map(|asked| asked.map(|answer| (answer, times(Method::Bits)))),
        }
    }

    fn contradiction() -> String {
        let error = "it is wrong, so the random tester or the prover has a mistake";
        assert!(prover::is_contradiction(error));
        error.into()
    }

    /// Asks about all rules again. The rules in `given` get these answers, and all others
    /// are proved. Gives each file that was saved before the end, and the result.
    fn repeat(old: &ProofFile, newer: bool, given: &[(&str, Given)]) -> Repeated {
        let (machine, abi) = (toymixed::machine(), toymixed::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let set = RuleSet::parse(&model, RULES).unwrap();
        let mut versions = old.versions.clone();
        if newer {
            versions.prover = "1".repeat(64);
        }
        let task = Task {
            set: &set,
            old: Some(old),
            again: true,
            origin: &Origin::HandWritten,
            limit: Duration::ZERO,
        };
        let ask = |rule: &Rule, _: Option<&Steps>| match given
            .iter()
            .find(|(name, _)| *name == rule.name)
        {
            Some((_, given)) => given(),
            None => {
                let is_open = is_open(&model, rule).unwrap();
                Ok(decision(Said::Proved, is_open.then_some(Ok(Said::Proved))))
            }
        };
        let (saved, reported) = (RefCell::new(vec![]), RefCell::new(vec![]));
        let save_now = |file: &ProofFile| {
            saved.borrow_mut().push(file.clone());
            Ok(())
        };
        let report = |proved: Proved| {
            let name = proved.rule.name.clone();
            reported.borrow_mut().push((name, saved.borrow().len()));
        };
        let result = prove_with(&model, versions, task, ask, save_now, report);
        Repeated {
            saved: saved.into_inner(),
            reported: reported.into_inner(),
            result,
        }
    }

    struct Repeated {
        saved: Vec<ProofFile>,
        /// Each rule, and how many files were saved when its answer was reported.
        reported: Vec<(String, usize)>,
        result: Result<ProofFile, String>,
    }

    fn proved_file() -> ProofFile {
        let empty = ProofFile {
            versions: Versions {
                prover: "0".repeat(64),
                isa: "0".repeat(64),
                abi: "0".repeat(64),
                z3: "4".into(),
            },
            entries: vec![],
        };
        let first = repeat(&empty, false, &[]);
        assert_eq!(first.saved, []);
        first.result.unwrap()
    }

    /// The file with another answer for one rule.
    fn with(file: &ProofFile, name: &str, answer: Answer) -> ProofFile {
        let mut file = file.clone();
        let mut entries = file.entries.iter_mut();
        entries.find(|entry| entry.name == name).unwrap().answer = answer;
        file
    }

    /// The same after a contradiction.
    fn contradicted(file: &ProofFile, name: &str, answer: Answer) -> ProofFile {
        let mut file = with(file, name, answer);
        let mut entries = file.entries.iter_mut();
        let entry = entries.find(|entry| entry.name == name).unwrap();
        entry.contradicted = true;
        assert_eq!(ProofFile::read(&file.to_string()), Ok(file.clone()));
        file
    }

    const NOT_SP: Answer = Answer::Proved {
        way: Way::Alone(Method::Bits),
        stack_pointer: Some(StackPointer::MustNot),
    };

    const WRONG: Given = || Ok(decision(Said::Wrong("example".into()), None));
    const NO: Given = || {
        Ok(decision(
            Said::Proved,
            Some(Ok(Said::Wrong("example".into()))),
        ))
    };
    const LATE: Given = || Ok(decision(Said::Unknown("time".into()), None));
    /// One word cannot say both ways, so the run stops.
    const TWO_WAYS: Given = || {
        let mut decision = decision(Said::Proved, None);
        decision.stack_pointer = Some(Ok((Said::Proved, times(Method::WholeNumbers))));
        Ok(decision)
    };

    /// Q356. A new version of the prover forgets it only for a rule that is from no run.
    #[test]
    fn a_contradiction_stays_in_the_files_of_a_run() {
        let (machine, abi) = (toymixed::machine(), toymixed::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let proved = proved_file();
        for origin in [
            Origin::Search("run-1".into()),
            Origin::Llm("run-1".into()),
            Origin::Llm("run-1/first".into()),
            Origin::HandWritten,
        ] {
            let of_run = origin != Origin::HandWritten;
            for (rule, stored) in [("sum", Answer::Wrong), ("may", NOT_SP)] {
                let mut honest = proved.clone();
                for entry in &mut honest.entries {
                    entry.origin = origin.clone();
                }
                let old = contradicted(&honest, rule, stored);
                let mut new = repeat(&old, true, &[]).result.unwrap();
                assert_ne!(new.versions, old.versions);
                let versions = std::mem::replace(&mut new.versions, old.versions.clone());
                assert_eq!(new, if of_run { old } else { honest.clone() }, "{rule}");
                // It stays each time, and `vb generate` then refuses a wrong rule.
                new.versions = versions.clone();
                assert_eq!(repeat(&new, true, &[]).result.unwrap().entries, new.entries);
                let mut set = RuleSet::parse(&model, RULES).unwrap();
                let allowed = Allowed {
                    hand_written: true,
                    ..Allowed::default()
                };
                let result = new.allow(&model, &versions, &mut set, allowed);
                assert_eq!(result.is_err(), of_run && rule == "sum", "{result:?}");
            }
            // An answer without a contradiction is only from the old version.
            let mut wrong = with(&proved, "sum", Answer::Wrong);
            wrong.entries[0].origin = origin.clone();
            let new = repeat(&wrong, true, &[]).result.unwrap();
            assert_eq!(new.entries[0].answer, proved.entries[0].answer);
            assert!(!new.entries[0].contradicted);
        }
    }

    #[test]
    fn a_contradiction_is_saved_at_once() {
        let proved = proved_file();
        let in_rule: Given = || Err(contradiction());
        let in_question: Given = || Ok(decision(Said::Proved, Some(Err(contradiction()))));
        for (rule, given, stored) in [
            ("sum", WRONG, Answer::Wrong),
            ("sum", in_rule, Answer::Wrong),
            ("may", WRONG, Answer::Wrong),
            ("may", NO, NOT_SP),
            ("may", in_question, NOT_SP),
        ] {
            let expected = contradicted(&proved, rule, stored);
            let done = repeat(&proved, false, &[(rule, given)]);
            assert_eq!(done.saved, std::slice::from_ref(&expected), "{rule}");
            // The other rules are asked, and stored as always.
            assert_eq!(done.result, Ok(expected), "{rule}");
            assert_eq!(done.reported.len(), 3);
            // It was saved before anybody saw the answer.
            let (_, count) = done.reported.iter().find(|(name, _)| name == rule).unwrap();
            assert_eq!(*count, 1, "{rule}");
        }

        // Then the run stops at another rule. What it said about others is not stored.
        let late = with(&proved, "sum", Answer::Unknown);
        let given = [("sum", WRONG), ("may", TWO_WAYS)];
        let done = repeat(&proved, false, &given);
        assert_eq!(done.saved, [contradicted(&proved, "sum", Answer::Wrong)]);
        assert!(done.result.unwrap_err().starts_with("may: "));
        // The rule at which it stops can have the contradiction itself.
        for (stored, kept) in [(NOT_SP, NOT_SP), (Answer::Wrong, Answer::Wrong)] {
            let old = with(&proved, "may", stored);
            let done = repeat(&old, false, &[("may", TWO_WAYS)]);
            assert_eq!(done.saved, [contradicted(&proved, "may", kept)]);
            assert!(done.result.is_err());
        }
        // Without a contradiction, nothing is.
        let done = repeat(&late, false, &[("may", TWO_WAYS)]);
        assert_eq!(done.saved, []);
        assert!(done.result.is_err());

        // Each one keeps those before it, and missing answers are only stored at the end.
        let given = [("sum", LATE), ("may", NO), ("last", WRONG)];
        let done = repeat(&proved, false, &given);
        let first = contradicted(&proved, "may", NOT_SP);
        let second = contradicted(&first, "last", Answer::Wrong);
        assert_eq!(done.saved, [first, second.clone()]);
        assert_eq!(done.result, Ok(with(&second, "sum", Answer::Unknown)));

        // A rule that the file does not have can contradict only itself.
        let mut shorter = proved.clone();
        shorter.entries.retain(|entry| entry.name != "sum");
        assert_eq!(repeat(&shorter, false, &[("sum", WRONG)]).saved, []);
        let done = repeat(&shorter, false, &[("sum", in_rule)]);
        assert_eq!(done.saved[0].entries.len(), 3);
        assert_eq!(done.saved[0].entries[2].answer, Answer::Wrong);

        // Lines of another prover must not get the first line of this one.
        for (given, is_in_one_run) in [(WRONG, false), (in_rule, true)] {
            let done = repeat(&proved, true, &[("sum", given)]);
            assert_eq!(done.saved, []);
            let sum = done.result.unwrap().entries.remove(0);
            assert_eq!(
                (sum.answer, sum.contradicted),
                (Answer::Wrong, is_in_one_run)
            );
        }
    }

    /// A run finds the contradiction itself, and the file gets the same line.
    #[test]
    fn a_contradiction_in_a_run_is_stored_in_the_same_way() {
        let (machine, abi) = (toymixed::machine(), toymixed::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let rules = RuleSet::parse(&model, RULES).unwrap().rules;
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/tests/proofs");
        fs::create_dir_all(folder).unwrap();
        let path = Path::new(folder).join("contradiction.proofs");
        let rule_file = path.with_extension("rules");
        fs::write(&rule_file, RULES).unwrap();
        let proved = proved_file();
        let store = |old: &ProofFile, rule: &Rule, about| {
            old.save(&path).unwrap();
            store_contradictions(&path, &model, &[(rule.clone(), about)]).unwrap();
            ProofFile::read(&fs::read_to_string(&path).unwrap()).unwrap()
        };
        let [sum, may, last] = &rules[..] else {
            panic!("there are three rules");
        };
        let read = |text: &str| RuleSet::parse(&model, text).unwrap().rules.remove(0);
        for (rule, about, given, answer) in [
            (sum, About::Rule, WRONG, Answer::Wrong),
            (may, About::Rule, WRONG, Answer::Wrong),
            (may, About::StackPointer, NO, NOT_SP),
        ] {
            let expected = repeat(&proved, false, &[(&rule.name, given)]).result;
            let expected = expected.unwrap();
            assert_eq!(expected, contradicted(&proved, &rule.name, answer));
            assert_eq!(store(&proved, rule, about), expected);
            // Once more changes nothing.
            assert_eq!(store(&expected, rule, about), expected);
        }
        // What refuses more stays.
        let wrong = contradicted(&proved, "may", Answer::Wrong);
        assert_eq!(store(&wrong, may, About::StackPointer), wrong);
        let late = with(&proved, "may", Answer::Unknown);
        let expected = contradicted(&proved, "may", Answer::UnknownNotSp);
        assert_eq!(store(&late, may, About::StackPointer), expected);
        // Another rule with this name.
        let mut other = sum.clone();
        other.name = "may".into();
        let expected = contradicted(&proved, "sum", Answer::Wrong);
        assert_eq!(store(&proved, &other, About::Rule), expected);
        // Each entry about the same rule changes.
        let mut both = proved.clone();
        both.entries.push(Entry {
            name: other.name.clone() + "_again",
            hash: {
                other.name += "_again";
                rule_hash(&model, &other, None).unwrap()
            },
            ..proved.entries[0].clone()
        });
        let expected = contradicted(&both, "sum", Answer::Wrong);
        let expected = contradicted(&expected, "may_again", Answer::Wrong);
        assert_eq!(store(&both, sum, About::Rule), expected);
        // The names of its values do not count (Q606), but which value is where does.
        let long = "select any\n (add (add $c $t) $a)\n ADD rd=$b rs1=$c rs2=$t\n \
                    ADD rd=$dst rs1=$b rs2=$a";
        let expected = contradicted(&proved, "last", Answer::Wrong);
        assert_eq!(store(&proved, &read(long), About::Rule), expected);
        let swapped = long.replace("rs1=$c rs2=$t", "rs1=$t rs2=$c");
        assert_eq!(store(&proved, &read(&swapped), About::Rule), proved);
        // One that the file does not have at all.
        other.name = "sum".into();
        other.pattern = last.pattern.clone();
        assert_eq!(store(&proved, &other, About::Rule), proved);
        // Several at once, also if the file does not have one of them.
        let all = [
            (sum, About::Rule),
            (&other, About::Rule),
            (may, About::StackPointer),
        ];
        let all = all.map(|(rule, about)| (rule.clone(), about));
        proved.save(&path).unwrap();
        let missing = store_contradictions(&path, &model, &all).unwrap();
        assert_eq!(missing, ["sum"]);
        let expected = contradicted(&proved, "sum", Answer::Wrong);
        let expected = contradicted(&expected, "may", NOT_SP);
        assert_eq!(fs::read_to_string(&path).unwrap(), expected.to_string());
        // Without the rules, nobody knows whether one has other names. The same names still count.
        proved.save(&path).unwrap();
        fs::write(&rule_file, "damaged").unwrap();
        let error = store_contradictions(&path, &model, &all).unwrap_err();
        assert!(error.contains("contradiction.rules: "), "{error}");
        assert_eq!(fs::read_to_string(&path).unwrap(), expected.to_string());
        fs::write(&rule_file, RULES).unwrap();
        // While `vb prove` is at work, it would replace the new line.
        proved.save(&path).unwrap();
        let lock = Lock::of(&rule_file).unwrap();
        let error = store_contradictions(&path, &model, &all).unwrap_err();
        assert!(error.contains("`vb prove` may be at work"), "{error}");
        assert_eq!(fs::read_to_string(&path).unwrap(), proved.to_string());
        lock.saver(&path, Some(&proved)).save(&proved).unwrap();
        drop(lock);
        store_contradictions(&path, &model, &all).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), expected.to_string());
        // Nobody may think that a damaged or missing file says it now.
        for damage in [Some("prover"), None] {
            let _ = fs::remove_file(&path);
            if let Some(text) = damage {
                fs::write(&path, text).unwrap();
            }
            let all = [(sum.clone(), About::Rule)];
            let error = store_contradictions(&path, &model, &all).unwrap_err();
            assert!(error.contains("contradiction.proofs: "), "{error}");
        }
    }

    /// Q382 and Q482. Of the rules, only the locked file counts, whatever its text is. Of the
    /// proofs, only the text does.
    #[test]
    fn saves_only_over_what_it_knows() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/tests/replaced");
        let folder = Path::new(folder);
        let _ = fs::remove_dir_all(folder);
        fs::create_dir_all(folder).unwrap();
        let [rules, path, other] =
            ["rules", "proofs", "other"].map(|e| folder.join("a").with_extension(e));
        let proved = proved_file();
        let marked = contradicted(&proved, "sum", Answer::Wrong);
        let late = with(&proved, "sum", Answer::Unknown);
        let write = |path: &Path, text: &str| fs::write(path, text).unwrap();
        type Change<'c> = &'c dyn Fn();
        let changes: [(&str, Option<&str>, Change); 11] = [
            ("nothing", None, &|| {}),
            // It is still the file that is locked, and each proof has the hash of its rule.
            ("another text in the same file", None, &|| write(&rules, "")),
            ("the same text in another file", Some("a.rules"), &|| {
                write(&other, RULES);
                fs::rename(&other, &rules).unwrap();
            }),
            ("a copy that keeps the time", Some("a.rules"), &|| {
                let time = fs::metadata(&rules).unwrap().modified().unwrap();
                fs::remove_file(&rules).unwrap();
                write(&rules, RULES);
                File::options()
                    .write(true)
                    .open(&rules)
                    .unwrap()
                    .set_modified(time)
                    .unwrap();
            }),
            ("no file", Some("a.rules"), &|| {
                fs::remove_file(&rules).unwrap();
            }),
            // Q482. The rule file stays, and only the text of the proofs counts.
            ("a contradiction in the proofs", Some("a.proofs"), &|| {
                marked.save(&path).unwrap();
            }),
            ("the same length and time", Some("a.proofs"), &|| {
                let time = fs::metadata(&path).unwrap().modified().unwrap();
                let text = proved.to_string();
                let changed = text.replacen("proved", "PROVED", 1);
                assert_eq!(changed.len(), text.len());
                write(&path, &changed);
                let file = File::options().write(true).open(&path).unwrap();
                file.set_modified(time).unwrap();
            }),
            ("a line more", Some("a.proofs"), &|| {
                write(&path, &format!("{proved}\n"));
            }),
            ("text that is none", Some("a.proofs"), &|| {
                fs::write(&path, [0xff]).unwrap();
            }),
            ("no proofs", Some("a.proofs"), &|| {
                fs::remove_file(&path).unwrap();
            }),
            ("the same proofs in another file", None, &|| {
                fs::remove_file(&path).unwrap();
                proved.save(&path).unwrap();
            }),
        ];
        let saved = || fs::read(&path).ok();
        for (what, replaced, change) in changes {
            write(&rules, RULES);
            let lock = Lock::of(&rules).unwrap();
            let _ = fs::remove_file(&path);
            // The first save is before the change, and the others are after it.
            let mut saver = lock.saver(&path, None);
            saver.save(&proved).unwrap();
            assert_eq!(saved(), Some(proved.to_string().into()), "{what}");
            change();
            let changed = saved();
            for new in [&late, &proved] {
                let result = saver.save(new);
                let Some(replaced) = replaced else {
                    assert_eq!(result, Ok(()), "{what}");
                    assert_eq!(saved(), Some(new.to_string().into()), "{what}");
                    continue;
                };
                assert_eq!(saved(), changed, "{what}");
                let error = result.unwrap_err();
                let expected = format!("{replaced} since this `vb prove` began");
                assert!(error.contains(&expected), "{what}: {error}");
                assert!(error.ends_with("Call `vb prove` again"), "{error}");
            }
        }

        // Before the first save, what was read counts.
        write(&rules, RULES);
        let lock = Lock::of(&rules).unwrap();
        for (read, now) in [
            (Some(&proved), Some(&marked)),
            (Some(&proved), None),
            (None, Some(&proved)),
        ] {
            let _ = fs::remove_file(&path);
            if let Some(now) = now {
                now.save(&path).unwrap();
            }
            let result = lock.saver(&path, read).save(&proved);
            assert!(result.unwrap_err().contains("a.proofs since"));
            assert_eq!(saved(), now.map(|now| now.to_string().into()));
            lock.saver(&path, now).save(&late).unwrap();
            assert_eq!(saved(), Some(late.to_string().into()));
        }
    }

    /// Q474. Otherwise `vb generate` would accept a rule that has no answer any more.
    #[test]
    fn two_ways_keep_no_old_proof_without_a_new_one() {
        let proved = proved_file();
        let failed: Given = || Err("Z3 failed".into());
        let unsupported: Given = || Ok(decision(Said::Unsupported("product".into()), None));
        for (given, answer) in [
            (LATE, Answer::Unknown),
            (failed, Answer::Error),
            (unsupported, Answer::Unsupported),
        ] {
            let done = repeat(&proved, false, &[("sum", given), ("may", TWO_WAYS)]);
            assert_eq!(done.saved, [with(&proved, "sum", answer)]);
            // It stops there, and the error is still about the rule with two ways.
            let error = done.result.unwrap_err();
            assert!(error.starts_with("may: bits proved the rule"), "{error}");
            assert_eq!(done.reported.len(), 2);

            // Nobody asked about the last rule yet, so its proof still counts.
            let done = repeat(&proved, false, &[("may", TWO_WAYS), ("last", given)]);
            assert_eq!(done.saved, []);
            assert!(done.result.is_err());

            // The old lines of another prover count for nothing.
            let done = repeat(&proved, true, &[("sum", given), ("may", TWO_WAYS)]);
            assert_eq!(done.saved, []);
            assert!(done.result.is_err());
        }

        // Neither new proofs nor new reasons for a missing one are stored.
        let open = with(&proved, "sum", Answer::Unknown);
        for given in [None, Some(("sum", failed))] {
            let given: Vec<_> = given.into_iter().chain([("may", TWO_WAYS)]).collect();
            let done = repeat(&open, false, &given);
            assert_eq!(done.saved, []);
            assert!(done.result.is_err());
        }

        // What an earlier answer said about the stack pointer stays, and so does a
        // contradiction that was found before.
        let no = with(&proved, "may", NOT_SP);
        let done = repeat(&no, false, &[("may", LATE), ("last", TWO_WAYS)]);
        assert_eq!(done.saved, [with(&proved, "may", Answer::UnknownNotSp)]);
        let given = [("sum", LATE), ("may", NO), ("last", TWO_WAYS)];
        let done = repeat(&proved, false, &given);
        let first = contradicted(&proved, "may", NOT_SP);
        let second = with(&first, "sum", Answer::Unknown);
        assert_eq!(done.saved, [first, second]);
        assert!(done.result.unwrap_err().starts_with("last: "));
    }

    /// Q498. The same for a rule that is proved again, but whose question about the stack
    /// pointer has no answer any more.
    #[test]
    fn two_ways_keep_no_old_answer_about_the_stack_pointer() {
        let proved = proved_file();
        let sp_unknown = |way| Answer::Proved {
            way: Way::Alone(way),
            stack_pointer: Some(StackPointer::Unknown),
        };
        let late: Given = || {
            Ok(decision(
                Said::Proved,
                Some(Ok(Said::Unknown("time".into()))),
            ))
        };
        let late_in_other_way: Given = || {
            let mut decision = decision(Said::Proved, Some(Ok(Said::Unknown("time".into()))));
            decision.times = times(Method::WholeNumbers);
            Ok(decision)
        };
        let expected = with(&proved, "may", sp_unknown(Method::Bits));
        // The new proof is not stored, so the way stays the old one.
        for given in [late, late_in_other_way] {
            let done = repeat(&proved, false, &[("may", given), ("last", TWO_WAYS)]);
            assert_eq!(done.saved, std::slice::from_ref(&expected));
            assert!(done.result.unwrap_err().starts_with("last: "));
            assert_eq!(ProofFile::read(&expected.to_string()), Ok(expected.clone()));
        }
        // Together with a rule that has no proof any more.
        let given = [("sum", LATE), ("may", late), ("last", TWO_WAYS)];
        let done = repeat(&proved, false, &given);
        assert_eq!(done.saved, [with(&expected, "sum", Answer::Unknown)]);
        // A normal end stores the same answer.
        let done = repeat(&proved, false, &[("may", late)]);
        assert_eq!((done.saved, done.result), (vec![], Ok(expected.clone())));

        // `not-sp` stays, and `sp-unknown` and the lines of another prover do not change.
        for (old, newer) in [
            (with(&proved, "may", NOT_SP), false),
            (expected, false),
            (proved.clone(), true),
        ] {
            let done = repeat(&old, newer, &[("may", late), ("last", TWO_WAYS)]);
            assert_eq!(done.saved, []);
            assert!(done.result.is_err());
        }
        // An answer that is still there stays, and so does one that nobody asked for yet.
        for given in [
            &[("last", TWO_WAYS)][..],
            &[("sum", TWO_WAYS), ("may", late)],
        ] {
            assert_eq!(repeat(&proved, false, given).saved, []);
        }
    }

    /// "No", then no answer in time or an error, then "yes".
    #[test]
    fn a_missing_answer_does_not_hide_a_contradiction() {
        let proved = proved_file();
        let no = with(&proved, "may", NOT_SP);
        let failed: Given = || Err("Z3 failed".into());
        for (missing, stored) in [(LATE, Answer::UnknownNotSp), (failed, Answer::ErrorNotSp)] {
            let late = repeat(&no, false, &[("may", missing)]);
            assert_eq!(late.saved, []);
            let late = late.result.unwrap();
            assert_eq!(late, with(&no, "may", stored));
            let late = ProofFile::read(&late.to_string()).unwrap();
            let expected = contradicted(&proved, "may", NOT_SP);
            let yes = repeat(&late, false, &[]);
            assert_eq!(yes.saved, std::slice::from_ref(&expected));
            assert_eq!(yes.result, Ok(expected.clone()));

            // The mark stays, whatever comes later, and `wrong` still wins.
            let again = repeat(&expected, false, &[("may", missing)]);
            assert_eq!(again.result, Ok(contradicted(&proved, "may", stored)));
            let again = repeat(&expected, false, &[("may", NO)]);
            assert_eq!(again.result, Ok(expected.clone()));
            let again = repeat(&expected, false, &[("may", WRONG)]);
            assert_eq!(
                again.result,
                Ok(contradicted(&proved, "may", Answer::Wrong))
            );
            // Another prover is asked as if nobody had answered before.
            for old in [&late, &expected] {
                let newer = repeat(old, true, &[]);
                assert_eq!(newer.saved, []);
                assert_eq!(newer.result.unwrap().entries, proved.entries);
            }
        }
    }
}
