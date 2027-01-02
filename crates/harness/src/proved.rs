//! The rules of a run. **Only a proved rule is ever one of them.**
//!
//! What makes this true is all in this file:
//!
//! - Only [`Marked::new`] makes a [`Marked`]. It reads the rule from the text itself, and
//!   asks whether the rule may move the stack pointer.
//! - Only [`prove`] makes a [`ProvedRule`], from a [`Marked`]. So what is proved is what
//!   the text says, and both questions of [`prover::decide`] have been asked. Nobody can
//!   change it afterwards.
//! - [`Rules::replace`] is the only function that changes the rules of a run. It takes
//!   only proved rules, for the same target.
//! - The log has only the texts, and they do not count as proved. [`Rules::restore`]
//!   proves them again.
//!
//! Whether a change is allowed or useful is decided elsewhere.
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    panic::{AssertUnwindSafe, catch_unwind},
    ptr,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use model::TargetModel;
use proofs::{Entry, Origin, Steps, rule_hash};
use prover::{Answer, Asked, Decision, Open, StepSettings, Times};
use rules::{
    Rule, RuleSet,
    cases::KnownCases,
    refuse_combines,
    stack_pointer::StackPointer as Known,
    steps,
    test::{About, Inputs},
    work_list::WorkList,
};
use search::try_in_parallel;
use serde::{Deserialize, Serialize};

use crate::{
    answers::{Answers, New},
    log::{
        BetterRules, Contradiction, Event, FactTimes, Line, Log, MovesSp, Proof, Questions,
        SearchedAgain, Solver, StackPointer, Verdict,
    },
    review::{no_list, waiting},
    run::Settings,
};

/// How an agent wants its rule to be proved. Nothing in it is believed: the prover shows
/// each step, and makes the claim from the rule alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InSteps {
    pub proof: steps::Proof,
    /// From [`Settings`].
    pub settings: StepSettings,
}

/// A rule, and whether the compiler may put its result in the stack pointer. This does
/// not say that the rule is right.
#[derive(Clone)]
pub struct Marked<'m> {
    model: &'m TargetModel<'m>,
    text: String,
    /// With [`Rule::moves_sp`].
    rule: Rule,
    /// Both questions are asked with exactly these. `None` without steps.
    steps: Option<InSteps>,
    /// `None` if there was nothing to ask.
    stack_pointer: Option<(Answer, Times)>,
}

impl<'m> Marked<'m> {
    /// Reads the only rule in a text, and asks about the stack pointer. Without an answer
    /// in time, [`Rule::moves_sp`] says so, and the compiler treats that like a no.
    pub fn new(model: &'m TargetModel<'m>, text: &str, limit: Duration) -> Result<Self, NotProved> {
        Self::in_steps(model, text, None, limit)
    }

    /// The same for a rule with the steps of an agent, if there are some. They are for both
    /// questions.
    pub fn in_steps(
        model: &'m TargetModel<'m>,
        text: &str,
        steps: Option<InSteps>,
        limit: Duration,
    ) -> Result<Self, NotProved> {
        let given = steps.clone();
        Self::with(model, text, steps, |rule| match given {
            None => prover::stack_pointer(model, rule, None, limit),
            Some(InSteps { proof, settings }) => {
                prover::stack_pointer_in_steps(model, rule, &proof, settings, limit)
            }
        })
    }

    fn with(
        model: &'m TargetModel<'m>,
        text: &str,
        steps: Option<InSteps>,
        ask: impl FnOnce(&Rule) -> Result<Option<(Answer, Times)>, String>,
    ) -> Result<Self, NotProved> {
        let rules = RuleSet::parse(model, text).map_err(NotProved::Error)?.rules;
        let count = rules.len();
        let [mut rule] = <[Rule; 1]>::try_from(rules)
            .map_err(|_| NotProved::Error(format!("expected one rule, not {count}")))?;
        let stack_pointer = no_crash(|| ask(&rule)).map_err(not_proved)?;
        let answer = stack_pointer.as_ref().map(|(answer, _)| answer);
        rule.moves_sp = Some(prover::moves_sp(model, &rule, answer));
        Ok(Self {
            model,
            text: text.into(),
            rule,
            steps,
            stack_pointer,
        })
    }

    pub fn rule(&self) -> &Rule {
        &self.rule
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// The rule as the prover gets it. With the mark, the proof would leave out the stack
    /// pointer where the answer is `no`.
    fn unmarked(&self) -> Rule {
        Rule {
            moves_sp: None,
            ..self.rule.clone()
        }
    }

    /// Whether the solver had no answer in time.
    pub fn is_late(&self) -> bool {
        matches!(self.stack_pointer, Some((Answer::Unknown(_), _)))
    }

    /// Asks again about the stack pointer, with more time if it is not enough. The rules of a run
    /// do not get this answer: they ask again when the run continues.
    pub fn ask_again(&self, limit: Duration) -> Result<Self, NotProved> {
        mark_longer(limit, |limit| {
            Self::in_steps(self.model, &self.text, self.steps.clone(), limit)
        })
    }

    /// What only the log says about the question, if there was one.
    pub fn question(&self) -> Option<StackPointer> {
        let (answer, times) = self.stack_pointer.as_ref()?;
        Some(StackPointer {
            rule: self.rule.name.clone(),
            text: Some(self.text.clone()),
            // Every answer is listed, so that a lack of time cannot count as a proved "no".
            answer: match answer.for_stack_pointer() {
                Known::May => MovesSp::Yes,
                Known::MustNot => MovesSp::No,
                Known::Unknown => MovesSp::TimedOut,
            },
            is_unsupported: matches!(answer, Answer::Unsupported(_)),
            solver: Solver::new(times, answer),
        })
    }

    /// What an agent hears about the stack pointer, if the compiler never puts the result
    /// there. It must see whether that is known, or only follows from a lack of time.
    pub fn stack_pointer(&self) -> Option<String> {
        const NEVER: &str = "the compiler never puts the result of this rule in the stack pointer";
        let (answer, _) = self.stack_pointer.as_ref()?;
        match answer {
            Answer::Proved => None,
            Answer::Wrong(example) => Some(format!(
                "no: {NEVER}, because the rule would be wrong there: {example}"
            )),
            Answer::Unsupported(reason) => Some(format!(
                "no: {NEVER}, because the rule cannot be used or proved there: {reason}"
            )),
            Answer::Unknown(Open { for_agents, .. }) => Some(format!(
                "no answer in time: the solver did not find out whether the result of this rule \
                 may be in the stack pointer ({for_agents}). It is not known to be wrong there, but \
                 {NEVER}. {}You can help the proof to make it faster, or leave the rule as it is",
                // Otherwise, the rule names the stack pointer, and there is nothing else.
                match self.rule.into {
                    None => "It can use the rule everywhere else. ",
                    Some(_) => "",
                }
            )),
        }
    }
}

/// The rule without its own name and its mark. The names of its values still count, unlike in
/// [`Rule::without_names`].
pub fn nameless(rule: &Rule) -> Rule {
    Rule {
        name: String::new(),
        moves_sp: None,
        ..rule.clone()
    }
}

/// The rules with their marks, as the work list and the generator need them.
pub fn set_of(rules: &[Marked]) -> RuleSet {
    RuleSet {
        rules: rules.iter().map(|marked| marked.rule.clone()).collect(),
    }
}

/// A prover that crashes has no answer. The others can go on.
fn no_crash<T>(ask: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(ask)).unwrap_or_else(|_| Err("the prover crashed".into()))
}

/// What an error of the prover means for a rule.
fn not_proved(error: String) -> NotProved {
    match prover::is_contradiction(&error) {
        true => NotProved::Contradicted(error),
        false => NotProved::Error(error),
    }
}

/// A rule that the prover has proved, for the target of the [`Marked`], with its answers to
/// both questions. If it has steps, they are those with which it is proved, and the
/// [`Marked`] has the same ones. So every repetition uses them, too.
#[derive(Clone)]
pub struct ProvedRule<'m>(Marked<'m>, Decision, Option<Steps>);

impl<'m> ProvedRule<'m> {
    pub fn marked(&self) -> &Marked<'m> {
        &self.0
    }
}

/// Why a rule is not proved. Only `Wrong` says that it is wrong.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NotProved {
    /// With inputs for which it is wrong.
    Wrong(String),
    /// The time was not enough, or the solver gave up.
    Unknown(String),
    /// It uses something that the prover cannot describe.
    Unsupported(String),
    /// There is no answer, for example because the prover failed.
    Error(String),
    /// Random inputs and the solver cannot both be right. The run stops then.
    Contradicted(String),
}

impl fmt::Display for NotProved {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let (kind, text) = match self {
            Self::Wrong(text) => ("wrong", text),
            Self::Unknown(text) => ("unknown", text),
            Self::Unsupported(text) => ("unsupported", text),
            Self::Error(text) => ("error", text),
            Self::Contradicted(text) => ("contradiction", text),
        };
        write!(f, "{kind}: {text}")
    }
}

/// Why rules that were proved before are not proved again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotAgain {
    /// Trying again later can help.
    Unproved(String),
    /// The prover or the log has a serious mistake. Nobody may try again. With one for each
    /// rule where this is known, and at least one.
    Wrong(Vec<Contradiction>),
}

impl NotAgain {
    pub fn contradictions(&self) -> &[Contradiction] {
        match self {
            Self::Unproved(_) => &[],
            Self::Wrong(all) => all,
        }
    }
}

/// What the designer hears if random inputs and the solver contradict each other about
/// the rule with this text.
pub fn contradiction(about: About, name: &str, rule: &str, both: &str) -> Contradiction {
    let reason = format!(
        "SERIOUS MISTAKE: two answers about the rule `{name}` contradict each other. The run \
         stops, and must not continue. Do not try again, and tell the designer. The answers: \
         {both}"
    );
    Contradiction::new(about, rule, reason)
}

/// The same if the search for rules finds such a contradiction. Its error has the rule.
pub fn contradiction_in_search(error: &str) -> Contradiction {
    let reason = format!(
        "SERIOUS MISTAKE: two answers contradict each other in the search. The run stops, \
         and must not continue. Do not try again, and tell the designer. The answers, and \
         the rule at the end: {error}"
    );
    Contradiction::new(About::Rule, error, reason)
}

/// Asks with this limit. Only if `is_late` is true for the answer, it asks again, with
/// twice and four times the limit.
fn with_more_time<T>(
    limit: Duration,
    ask: impl Fn(Duration) -> T,
    is_late: impl Fn(&T) -> bool,
) -> T {
    let mut factor = 1;
    loop {
        let answer = ask(limit * factor);
        if factor == 4 || !is_late(&answer) {
            return answer;
        }
        factor *= 2;
    }
}

/// For a rule that was proved before, also by the search: if it takes longer now, the
/// computer is probably busy, so it gets more time.
pub fn prove_longer<'m>(
    limit: Duration,
    prove: impl Fn(Duration) -> (Result<ProvedRule<'m>, NotProved>, Proof),
) -> (Result<ProvedRule<'m>, NotProved>, Proof) {
    with_more_time(limit, prove, |(result, _)| {
        matches!(result, Err(NotProved::Unknown(_)))
    })
}

/// The same for the second proof of a rule that the search found. Here, an error of the
/// tool such as a crash gets more tries too (Q279): the rule is left out afterwards, and a
/// rare crash must not change which rules a run has. When a run continues, an error
/// instead stops the program, and nothing is lost.
pub fn prove_found<'m>(
    limit: Duration,
    prove: impl Fn(Duration) -> (Result<ProvedRule<'m>, NotProved>, Proof),
) -> (Result<ProvedRule<'m>, NotProved>, Proof) {
    with_more_time(limit, prove, |(result, _)| {
        matches!(result, Err(NotProved::Unknown(_) | NotProved::Error(_)))
    })
}

/// The same as [`prove_longer`] for the question about the stack pointer (Q184, Q274). The answer can still be
/// late, see [`Marked::is_late`].
pub fn mark_longer<'m>(
    limit: Duration,
    mark: impl Fn(Duration) -> Result<Marked<'m>, NotProved>,
) -> Result<Marked<'m>, NotProved> {
    with_more_time(limit, mark, |marked| {
        marked.as_ref().is_ok_and(Marked::is_late)
    })
}

/// The same as [`prove_found`] for the question about the stack pointer.
pub fn mark_found<'m>(
    limit: Duration,
    mark: impl Fn(Duration) -> Result<Marked<'m>, NotProved>,
) -> Result<Marked<'m>, NotProved> {
    with_more_time(limit, mark, |marked| match marked {
        Ok(marked) => marked.is_late(),
        Err(why) => matches!(why, NotProved::Error(_)),
    })
}

/// Whether nobody may try again. After such an error, no other rule has to be asked: nobody
/// can use any rule of the run then.
fn is_wrong(why: &NotAgain) -> bool {
    matches!(why, NotAgain::Wrong(_))
}

/// Proves a rule of the run again.
fn prove_again<'m>(
    limit: Duration,
    marked: &Marked<'m>,
) -> Result<(ProvedRule<'m>, Proof), NotProved> {
    let (result, proof) = prove_longer(limit, |limit| prove(marked, limit));
    Ok((result?, proof))
}

/// The example, if the prover says now that this rule is wrong, and nothing else is the matter
/// with it. `None` for every other answer, such as a lack of time, and also if an answer about
/// the stack pointer contradicts one in the log: [`Rules::restore`] then says what it means.
pub fn refused_now(
    model: &TargetModel,
    rule: &Logged,
    answers: &Answers,
    settings: &Settings,
) -> Option<String> {
    let steps = rule.in_steps(settings);
    let marked = Marked::in_steps(model, &rule.text, steps, settings.stack_pointer_limit);
    let marked = marked.ok()?;
    let new = New::stack_pointer(&marked);
    if new.is_some_and(|new| answers.against(&new).is_some()) {
        return None;
    }
    match prove_again(settings.proof_limit, &marked) {
        Err(NotProved::Wrong(example)) => Some(example),
        _ => None,
    }
}

/// What it means if a rule that was proved before is not proved now.
pub fn unproved(name: &str, text: &str, why: NotProved) -> NotAgain {
    match why {
        NotProved::Wrong(example) => {
            let reason = format!(
                "SERIOUS MISTAKE: the rule `{name}` was proved before, and now there is an \
                 example for which it is wrong. The prover is wrong, or somebody changed the \
                 files of the run. Do not try again, and tell the designer. The example: {example}"
            );
            NotAgain::Wrong(vec![Contradiction::new(About::Rule, text, reason)])
        }
        NotProved::Contradicted(both) => {
            NotAgain::Wrong(vec![contradiction(About::Rule, name, text, &both)])
        }
        why => NotAgain::Unproved(format!(
            "the rule `{name}` was proved before, but not again: {why}"
        )),
    }
}

/// The same for a rule in the log. If it is wrong now, the reason says in which line it is
/// proved. If the prover has contradicted itself in one answer, both sides are new, and no line
/// has one of them.
fn unproved_again(answers: &Answers, rule: &Rule, text: &str, why: NotProved) -> NotAgain {
    let result = Err::<(), _>(why.clone());
    match (
        unproved(&rule.name, text, why),
        New::rule(rule, text, &result),
    ) {
        (NotAgain::Wrong(all), Some(new)) => {
            let all = all.into_iter().map(|why| answers.explain(&new, why));
            NotAgain::Wrong(all.collect())
        }
        (why, _) => why,
    }
}

/// Why a run does not continue if the solver still has no answer about the stack pointer
/// for some rules, and an entry depends on it (Q184 and Q198). An entry that was covered
/// could be open otherwise, only because the computer is busy.
fn no_answer_again(cases: &Arc<KnownCases>, rules: &[Marked]) -> Option<String> {
    let late = rules.iter().filter(|marked| marked.is_late());
    let mut late: BTreeSet<_> = late.map(|marked| marked.rule.name.clone()).collect();
    if late.is_empty() {
        return None;
    }
    let entries = WorkList::decided_with(cases, &set_of(rules));
    let entries = entries.map_err(|why| no_list(cases.model, why));
    let entries = entries.and_then(|list| {
        let (indices, names): (Vec<_>, Vec<_>) = waiting(cases, rules, &list)?.into_iter().unzip();
        let entries = indices.into_iter().map(|index| &*list.entries[index].name);
        Ok((Vec::from_iter(entries).join(", "), names.concat()))
    });
    let entries = match entries {
        Err((_, error)) => format!("The tool cannot say which entries depend on this: {error}"),
        Ok((_, names)) if names.is_empty() => return None,
        Ok((entries, names)) => {
            late.retain(|name| names.contains(name));
            format!("These entries depend on it: {entries}")
        }
    };
    let late: Vec<_> = late.iter().map(|name| format!("`{name}`")).collect();
    Some(format!(
        "the solver has no answer in time whether the results of these rules may be in the stack \
         pointer, also with four times the limit: {}. {entries}. So the run does not continue. \
         Nothing is lost, and nothing has changed. Continue the run later, when the computer is \
         less busy",
        late.join(", ")
    ))
}

/// Proves a rule. Also returns what only the log may say about it.
///
/// If a run ever uses stored proofs, they belong here: a stored one can replace the call of
/// the prover if nothing changed that it depends on.
pub fn prove<'m>(
    marked: &Marked<'m>,
    limit: Duration,
) -> (Result<ProvedRule<'m>, NotProved>, Proof) {
    prove_with(marked, |rule| match &marked.steps {
        None => {
            let asked = prover::ask(marked.model, rule, About::Rule, None, limit)?;
            Ok((asked, vec![]))
        }
        Some(InSteps { proof, settings }) => {
            let (model, about) = (marked.model, About::Rule);
            prover::ask_in_steps(model, rule, about, proof, *settings, limit)
        }
    })
}

/// The answer of the prover, and the times of the facts.
type InStepsAsked = (Asked, Vec<(String, Times)>);

fn prove_with<'m>(
    marked: &Marked<'m>,
    ask: impl FnOnce(&Rule) -> Result<InStepsAsked, String>,
) -> (Result<ProvedRule<'m>, NotProved>, Proof) {
    let start = Instant::now();
    let rule = marked.unmarked();
    let (answer, tested, only_near, solver, facts) = match no_crash(|| ask(&rule)) {
        Ok(((tested, answer, times), facts)) => {
            let only_near = tested.as_ref().ok().and_then(Inputs::only_near);
            let only_near = only_near.map(ToString::to_string);
            let decision = Decision {
                tested: tested.clone(),
                answer: answer.clone(),
                times,
                stack_pointer: marked.stack_pointer.clone().map(Ok),
            };
            let tested = tested.map_or_else(|failure| failure.to_string(), |i| i.to_string());
            let solver = Solver::new(&times, &answer);
            (Ok((answer, decision)), tested, only_near, solver, facts)
        }
        Err(error) => (Err(error), String::new(), None, Solver::default(), vec![]),
    };
    // Every other answer is listed, so that a new one cannot count as a proof.
    let result = match answer {
        Ok((Answer::Proved, decision)) => {
            with_steps(marked, &rule, decision, &facts).map_err(NotProved::Error)
        }
        Ok((Answer::Wrong(example), _)) => Err(NotProved::Wrong(example)),
        Ok((Answer::Unknown(open), _)) => Err(NotProved::Unknown(open.for_agents)),
        Ok((Answer::Unsupported(reason), _)) => Err(NotProved::Unsupported(reason)),
        Err(error) => Err(not_proved(error)),
    };
    let proof = Proof {
        answer: Verdict::of(&result),
        solver,
        only_near,
        facts: facts.iter().map(FactTimes::new).collect(),
        ..Proof::since(start, &rule, &marked.text, tested)
    };
    (result, proof)
}

/// The rule after its proof. Its steps say from now on how each fact was proved.
fn with_steps<'m>(
    marked: &Marked<'m>,
    rule: &Rule,
    decision: Decision,
    facts: &[(String, Times)],
) -> Result<ProvedRule<'m>, String> {
    let mut marked = marked.clone();
    let steps = match &mut marked.steps {
        None => None,
        Some(InSteps { proof, .. }) => {
            let steps = Steps::new(marked.model, rule, proof, facts)?;
            *proof = steps.proof(marked.model, rule)?;
            Some(steps)
        }
    };
    Ok(ProvedRule(marked, decision, steps))
}

/// A change as the log has it: only texts, without a proof.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Change {
    /// The line of the call that asked for it.
    call: u64,
    removed: Vec<String>,
    added: Vec<String>,
    /// For each new rule, the name of the removed one whose place it gets. Empty if all of them
    /// get the place of the first removed one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    places: Vec<String>,
    /// The steps with which new rules are proved, by the name of the rule, as [`Steps`]
    /// writes them. Most rules have none.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    steps: BTreeMap<String, String>,
}

impl Change {
    pub fn call(&self) -> u64 {
        self.call
    }

    /// The text of each new rule.
    pub fn added(&self) -> &[String] {
        &self.added
    }
}

/// Refuses `combine` rules: a run of the selection harness has none, neither a submitted one
/// nor one from its log. An optimization takes them.
pub fn only_selection<'r>(rules: impl IntoIterator<Item = &'r Rule>) -> Result<(), String> {
    let refused = refuse_combines(rules);
    refused.map_err(|error| format!("{error}. This run takes only `select` and `rewrite`"))
}

/// A rule as only the log has it, so it does not count as proved.
#[derive(Clone, Debug)]
pub struct Logged {
    pub name: String,
    pub text: String,
    /// The steps that must prove it again.
    pub steps: Option<steps::Proof>,
    /// The line of the call that added it.
    pub call: u64,
    /// See [`View::number`].
    pub number: u64,
    /// The line of the change itself.
    pub changed: u64,
}

impl Logged {
    pub(crate) fn in_steps(&self, settings: &Settings) -> Option<InSteps> {
        let proof = self.steps.clone()?;
        Some(InSteps {
            proof,
            settings: settings.in_steps(),
        })
    }

    /// The steps as a log has them.
    pub(crate) fn steps_text(&self, model: &TargetModel) -> Option<String> {
        let text = self.steps.as_ref()?.text(model);
        let (_, lines) = text.split_once('\n').expect("the first line has an end");
        Some(lines.into())
    }
}

/// The rules after the changes in a log. Nothing is proved here.
pub fn rules_after(model: &TargetModel, lines: &[Line]) -> Result<Vec<Logged>, String> {
    let mut texts = vec![];
    let is_optimization = is_optimization(lines);
    let mut changes = 0;
    for line in lines {
        let start: Vec<_>;
        let (call, removed, new, places, mut steps) = match &line.event {
            Event::Changed(change) => {
                changes += 1;
                let steps = change.steps.clone();
                let Change {
                    call,
                    removed,
                    added,
                    places,
                    ..
                } = change;
                (*call, &removed[..], added, &places[..], steps)
            }
            // Those of another run, in its order.
            Event::Optimizes(first) => {
                start = first.rules.iter().map(|rule| rule.text.clone()).collect();
                (line.number, &[][..], &start, &[][..], first.steps.clone())
            }
            _ => continue,
        };
        let explain = |error| format!("line {} of the log: {error}", line.number + 1);
        let mut added = vec![];
        for text in new {
            let parts = RuleSet::split(model, text);
            for (text, rule) in parts.map_err(|why| explain(why.into()))? {
                let steps = steps.remove(&rule.name);
                let steps = steps.map(|steps| Steps::read(model, &rule, &steps));
                added.push(Logged {
                    steps: steps.transpose().map_err(explain)?,
                    name: rule.name,
                    text,
                    call,
                    number: if is_optimization { changes } else { call },
                    changed: line.number,
                });
            }
        }
        if let Some(name) = steps.keys().next() {
            return Err(explain(format!("steps for `{name}`, which is not added")));
        }
        let changed = match places {
            [] => exchange(texts, |rule| &rule.name, removed, added),
            _ => exchange_in_places(texts, removed, added, places),
        };
        texts = changed.map_err(explain)?;
    }
    Ok(texts)
}

/// The rules after the log of a run, and those that a later part of it has replaced with better
/// ones. An answer about one of these still contradicts others as before (Q625): only the cost
/// of the rule was the reason, and earlier parts have used it. Not one that the prover has
/// refused (Q623): see [`Answers::with_refusals`].
pub fn rules_of_run(model: &TargetModel, lines: &[Line]) -> Result<Vec<Logged>, String> {
    let mut all = rules_after(model, lines)?;
    for (index, line) in lines.iter().enumerate() {
        let Event::Changed(change) = &line.event else {
            continue;
        };
        let Some(better) = better_rules_of(&lines[..index], change) else {
            continue;
        };
        let refused = better.searched_again.as_ref().map(|again| &again.old_name);
        let mut before = rules_after(model, &lines[..index])?;
        before.retain(|rule| change.removed.contains(&rule.name) && Some(&rule.name) != refused);
        all.extend(before);
    }
    Ok(all)
}

/// The later part of a run that made this change. `before` has the lines before it.
fn better_rules_of<'l>(before: &'l [Line], change: &Change) -> Option<&'l BetterRules> {
    let line = before.iter().find(|line| line.number == change.call)?;
    match &line.event {
        Event::BetterRules(better) => Some(better),
        _ => None,
    }
}

/// What later parts of a run have refused and replaced, each with its line.
pub fn refusals_in(lines: &[Line]) -> impl Iterator<Item = (u64, &SearchedAgain)> {
    lines.iter().enumerate().filter_map(|(index, line)| {
        let Event::Changed(change) = &line.event else {
            return None;
        };
        let better = better_rules_of(&lines[..index], change)?;
        Some((change.call, better.searched_again.as_ref()?))
    })
}

fn is_optimization(lines: &[Line]) -> bool {
    let first = lines.first().map(|line| &line.event);
    matches!(first, Some(Event::Optimizes(_)))
}

/// Why a change did not happen.
#[derive(Debug, PartialEq, Eq)]
pub enum NotChanged {
    /// Another one came first, so whoever checked this one must check it again.
    Outdated,
    Refused(String),
}

/// Better rules in the place of old ones, with all rules of the run proved again. The log does not
/// have the change yet.
pub struct Better<'m> {
    rules: Rules<'m>,
    change: Change,
}

impl<'m> Better<'m> {
    /// `lines` is the whole log of the run, and `event` the next line, still without the answers
    /// that this returns. Nothing is written. The old rules that are replaced are not proved: nobody
    /// uses them any more.
    pub fn prove(
        cases: &Arc<KnownCases<'m>>,
        lines: &[Line],
        event: &BetterRules,
        answers: &mut Answers,
        settings: &Settings,
    ) -> Result<(Self, Questions), NotAgain> {
        let call = lines.len() as u64;
        let mut change = Change {
            call,
            removed: vec![],
            added: vec![],
            places: vec![],
            // The search proves without steps.
            steps: BTreeMap::new(),
        };
        for (old_name, new) in event.changes() {
            change.removed.push(old_name.clone());
            if !change.added.contains(new) {
                change.added.push(new.clone());
                change.places.push(old_name.clone());
            }
        }
        let line = |number, event| Line {
            number,
            milliseconds: 0,
            event,
        };
        let mut lines = lines.to_vec();
        lines.push(line(call, Event::BetterRules(Box::new(event.clone()))));
        lines.push(line(call + 1, Event::Changed(change.clone())));
        let (rules, questions) = Rules::restore(cases, &lines, answers, settings)?;
        Ok((Self { rules, change }, questions))
    }

    pub fn rules(&self) -> &Rules<'m> {
        &self.rules
    }

    /// Writes both lines. `event` is that of [`Self::prove`], with the answers. If the program is
    /// killed between them, the run has no new rules, and this can be repeated.
    pub fn commit(
        self,
        event: BetterRules,
        log: &mut Log,
    ) -> Result<(Rules<'m>, [Line; 2]), String> {
        let Self { rules, change } = self;
        let mut append = |event: Event| {
            let number = log.append(event.clone())?;
            Ok::<_, String>(Line {
                number,
                milliseconds: 0,
                event,
            })
        };
        let first = append(Event::BetterRules(Box::new(event)))?;
        if first.number != change.call {
            return Err("the log has other lines than before the proofs".into());
        }
        let second = append(Event::Changed(change))?;
        Ok((rules, [first, second]))
    }
}

#[derive(Clone)]
pub struct Rules<'m> {
    model: &'m TargetModel<'m>,
    rules: Vec<Accepted<'m>>,
    /// Counts the changes.
    version: u64,
    /// Whether they are those of an optimization. See [`View::number`].
    is_optimization: bool,
}

#[derive(Clone)]
struct Accepted<'m> {
    rule: ProvedRule<'m>,
    number: u64,
}

/// A rule of a run, to look at it.
pub struct View<'a> {
    pub rule: &'a Rule,
    pub text: &'a str,
    /// With its name, it says which rule this is, also after another one got the same name. In
    /// a run of the selection harness, it is the line of the call that added the rule. An
    /// optimization counts the accepted changes, so 0 is a rule of the start: a line of the log
    /// would show an agent how much the others do.
    pub number: u64,
}

impl<'m> Rules<'m> {
    /// A run starts without rules.
    pub fn new(model: &'m TargetModel<'m>) -> Self {
        Self {
            model,
            rules: vec![],
            version: 0,
            is_optimization: false,
        }
    }

    /// The rules after the changes in a log. For each one that is left, both questions
    /// are asked again, several at the same time, and the log gets the answers in the order
    /// of the rules. An error if one contradicts another one, or an answer in the log.
    /// `answers` has those in the log, and gets the new ones.
    pub fn restore(
        cases: &Arc<KnownCases<'m>>,
        lines: &[Line],
        answers: &mut Answers,
        settings: &Settings,
    ) -> Result<(Self, Questions), NotAgain> {
        let model = cases.model;
        Self::restore_with(cases, lines, answers, settings, |text, steps, limit| {
            Marked::in_steps(model, text, steps, limit)
        })
    }

    fn restore_with(
        cases: &Arc<KnownCases<'m>>,
        lines: &[Line],
        answers: &mut Answers,
        settings: &Settings,
        mark: impl Fn(&str, Option<InSteps>, Duration) -> Result<Marked<'m>, NotProved> + Sync,
    ) -> Result<(Self, Questions), NotAgain> {
        let model = cases.model;
        let texts = rules_after(model, lines).map_err(NotAgain::Unproved)?;
        if !is_optimization(lines) {
            let read = |rule: &Logged| RuleSet::parse(model, &rule.text);
            let read = texts.iter().map(read).collect::<Result<Vec<_>, _>>();
            let read = read.and_then(|sets| only_selection(sets.iter().flat_map(|set| &set.rules)));
            read.map_err(NotAgain::Unproved)?;
        }
        let changes = lines.iter().map(|line| &line.event);
        let version = changes.filter(|event| matches!(event, Event::Changed(_)));
        let version = version.count() as u64;
        // The answers, with the index of the rule. Contradictions are no error yet, because
        // another one can be worse: the rule itself can be wrong. And each such rule must be
        // known at the end, because the others stay as they are in the files of the run.
        let found = Mutex::new(vec![]);
        let ask = |(index, rule): &(usize, &Logged)| {
            let Logged { name, text, .. } = rule;
            let find = |about, answer: Result<Marked<'m>, Contradiction>| {
                let all = found.lock();
                let mut all = all.unwrap_or_else(PoisonError::into_inner);
                all.push((*index, about, answer));
            };
            let steps = rule.in_steps(settings);
            let limit = settings.stack_pointer_limit;
            let marked = mark_longer(limit, |limit| mark(text, steps.clone(), limit));
            let marked = match marked {
                Err(NotProved::Contradicted(both)) => {
                    let both = contradiction(About::StackPointer, name, text, &both);
                    find(About::StackPointer, Err(both));
                    // Only to ask about the rule itself. It never gets into the run.
                    Marked::with(model, text, steps, |_| Ok(None))
                }
                marked => {
                    if let Ok(marked) = &marked {
                        find(About::StackPointer, Ok(marked.clone()));
                    }
                    marked
                }
            };
            let marked = marked.map_err(|why| unproved(name, text, why))?;
            let proved = prove_again(settings.proof_limit, &marked);
            if proved.is_ok() {
                find(About::Rule, Ok(marked.clone()));
            }
            proved.map_err(|why| unproved_again(answers, marked.rule(), text, why))
        };
        let indexed: Vec<_> = texts.iter().enumerate().collect();
        let proved = try_in_parallel(settings.proofs_at_once, &indexed, ask, is_wrong);
        let mut found = found.into_inner().unwrap_or_else(PoisonError::into_inner);
        found.sort_by_key(|(index, ..)| *index);
        // One after the other, because the same rule can be there with two names: then both
        // answers are new.
        let contradictions = found.into_iter().filter_map(|(_, about, answer)| {
            let marked = match answer {
                Ok(marked) => marked,
                Err(both) => return Some(both),
            };
            let new = match about {
                About::StackPointer => New::stack_pointer(&marked),
                About::Rule => New::rule(marked.rule(), marked.text(), &Ok(())),
            };
            answers.add_new(&new?)
        });
        let contradictions: Vec<_> = contradictions.collect();
        let proved = match proved {
            Err(NotAgain::Wrong(wrong)) => {
                let all = wrong.into_iter().chain(contradictions);
                return Err(NotAgain::Wrong(all.collect()));
            }
            // Also if another rule has no proof in time.
            _ if !contradictions.is_empty() => return Err(NotAgain::Wrong(contradictions)),
            proved => proved?,
        };
        let mut rules = Self::new(model);
        let mut questions = Questions::default();
        for (Logged { number, .. }, (rule, proof)) in texts.iter().zip(proved) {
            questions.stack_pointer.extend(rule.marked().question());
            questions.proofs.push(proof);
            let added = rules.replace(*number, &[], vec![rule]);
            added.map_err(NotAgain::Unproved)?;
        }
        if let Some(reason) = no_answer_again(cases, &rules.marked()) {
            return Err(NotAgain::Unproved(reason));
        }
        rules.version = version;
        rules.is_optimization = is_optimization(lines);
        Ok((rules, questions))
    }

    /// Proves all rules again, several at the same time. Returns the same rules with the new
    /// answers, and what the log says about the proofs, both in the order of the rules.
    pub fn prove_again(&self, settings: &Settings) -> Result<(Self, Questions), NotAgain> {
        let ask = |Accepted { rule, .. }: &Accepted<'m>| {
            let marked = rule.marked();
            let proved = prove_again(settings.proof_limit, marked);
            proved.map_err(|why| unproved(&marked.rule.name, &marked.text, why))
        };
        let proved = try_in_parallel(settings.proofs_at_once, &self.rules, ask, is_wrong)?;
        let mut again = self.clone();
        let mut questions = Questions::default();
        for (accepted, (rule, proof)) in again.rules.iter_mut().zip(proved) {
            accepted.rule = rule;
            questions.proofs.push(proof);
        }
        Ok((again, questions))
    }

    /// The text of a rule file.
    pub fn text(&self) -> String {
        let texts: Vec<_> = self.views().map(|view| view.text).collect();
        texts.join("\n\n") + "\n"
    }

    /// What the file with the proofs says about the rules, in their order. `origin_of` says
    /// where a rule is from. Nothing is proved for this: the answers are those that let the
    /// rules in.
    pub fn entries(
        &self,
        origin_of: impl Fn(&View) -> Result<Origin, String>,
    ) -> Result<Vec<Entry>, String> {
        let rules = self.rules.iter().zip(self.views());
        let entries = rules.map(|(Accepted { rule, .. }, view)| {
            let ProvedRule(marked, decision, steps) = rule;
            let steps = steps.as_ref();
            let name = &marked.rule.name;
            let explain = |error| format!("the proof of `{name}` cannot be stored: {error}");
            let answer = proofs::Answer::new(&Ok(decision.clone()), steps);
            Ok(Entry {
                name: name.clone(),
                hash: rule_hash(self.model, &marked.unmarked(), steps).map_err(explain)?,
                answer: answer.map_err(explain)?,
                steps: steps.cloned(),
                // A contradicted run writes no files any more. Files from before stay as they
                // are, see `docs/harnesses.md`, "The file with the proofs".
                contradicted: false,
                origin: origin_of(&view).map_err(explain)?,
            })
        });
        entries.collect()
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn marked(&self) -> Vec<Marked<'m>> {
        let rules = self.rules.iter();
        rules
            .map(|accepted| accepted.rule.marked().clone())
            .collect()
    }

    pub fn views(&self) -> impl Iterator<Item = View<'_>> {
        self.rules.iter().map(|Accepted { rule, number }| View {
            rule: &rule.0.rule,
            text: &rule.0.text,
            number: *number,
        })
    }

    pub fn number_of(&self, name: &str) -> Option<u64> {
        let view = self.views().find(|view| view.rule.name == name);
        view.map(|view| view.number)
    }

    /// Makes a change that was checked for this version of the rules, all of it or
    /// nothing. It is in the log before anybody can see it. Returns its line.
    pub fn commit(
        &mut self,
        version: u64,
        call: u64,
        removed: &[String],
        added: Vec<ProvedRule<'m>>,
        log: &mut Log,
    ) -> Result<(u64, Event), NotChanged> {
        if version != self.version {
            return Err(NotChanged::Outdated);
        }
        let change = Change {
            call,
            removed: removed.to_vec(),
            added: added.iter().map(|rule| rule.0.text.clone()).collect(),
            places: vec![],
            steps: added
                .iter()
                .filter_map(|ProvedRule(marked, _, steps)| {
                    Some((marked.rule.name.clone(), steps.as_ref()?.to_string()))
                })
                .collect(),
        };
        let mut after = self.clone();
        after.version += 1;
        let number = match self.is_optimization {
            true => after.version,
            false => call,
        };
        after
            .replace(number, removed, added)
            .map_err(NotChanged::Refused)?;
        // From here on, nothing can fail or crash. Otherwise, a call that ends with an
        // error could have made a change.
        let event = Event::Changed(change);
        let line = log.append(event.clone()).map_err(NotChanged::Refused)?;
        *self = after;
        Ok((line, event))
    }

    /// The only function that changes the rules.
    fn replace(
        &mut self,
        number: u64,
        removed: &[String],
        added: Vec<ProvedRule<'m>>,
    ) -> Result<(), String> {
        if !added.iter().all(|rule| ptr::eq(rule.0.model, self.model)) {
            return Err("a rule was proved for another target".into());
        }
        let added = added.into_iter().map(|rule| Accepted { rule, number });
        let rules = self.rules.clone();
        self.rules = exchange(rules, |a| &a.rule.0.rule.name, removed, added.collect())?;
        Ok(())
    }
}

/// The rules after a change, to check them before the proofs. A new one can have the name of
/// another one here, so that an answer can also say what else is wrong. [`Rules::commit`]
/// refuses that.
pub fn preview<'m>(
    rules: Vec<Marked<'m>>,
    removed: &[String],
    added: Vec<Marked<'m>>,
) -> Result<Vec<Marked<'m>>, String> {
    exchange_any(rules, |marked| &marked.rule.name, removed, added)
}

/// Like [`exchange_any`], but no two rules can have the same name.
fn exchange<T>(
    rules: Vec<T>,
    name: impl Fn(&T) -> &str,
    removed: &[String],
    added: Vec<T>,
) -> Result<Vec<T>, String> {
    let new: Vec<_> = added.iter().map(|rule| name(rule).to_owned()).collect();
    let rules = exchange_any(rules, &name, removed, added)?;
    let count = |new: &String| rules.iter().filter(|rule| name(rule) == new).count();
    match new.iter().find(|name| count(name) > 1) {
        Some(name) => Err(format!("there is already a rule named `{name}`")),
        None => Ok(rules),
    }
}

/// The same, but each new rule gets the place of the removed one with this name.
fn exchange_in_places(
    mut rules: Vec<Logged>,
    removed: &[String],
    added: Vec<Logged>,
    places: &[String],
) -> Result<Vec<Logged>, String> {
    if added.len() != places.len() {
        return Err("another number of places than of new rules".into());
    }
    for (new, place) in added.into_iter().zip(places) {
        let is_old = |rule: &Logged| rule.name == *place && removed.contains(place);
        let index = rules.iter().position(is_old);
        let index = index.ok_or_else(|| format!("no removed rule has the place `{place}`"))?;
        rules[index] = new;
    }
    // Those that are left share a new rule with another one. All names are checked here.
    let others = removed.iter().filter(|name| !places.contains(name));
    let others: Vec<_> = others.cloned().collect();
    let rules = exchange(rules, |rule| &rule.name, &others, vec![])?;
    let mut names = BTreeSet::new();
    match rules.iter().find(|rule| !names.insert(&rule.name)) {
        Some(rule) => Err(format!("there is already a rule named `{}`", rule.name)),
        None => Ok(rules),
    }
}

/// Removes the rules with these names, and adds others in the place of the first of
/// them, or at the end if none is removed. The compiler uses the order to choose between
/// rules that are equally good otherwise.
fn exchange_any<T>(
    mut rules: Vec<T>,
    name: impl Fn(&T) -> &str,
    removed: &[String],
    added: Vec<T>,
) -> Result<Vec<T>, String> {
    let mut place = rules.len();
    for wanted in removed {
        let index = rules.iter().position(|rule| name(rule) == wanted);
        let index = index.ok_or_else(|| format!("there is no rule named `{wanted}`"))?;
        rules.remove(index);
        // Removing an earlier rule moves the place, too.
        place = place.min(index);
    }
    rules.splice(place..place, added);
    Ok(rules)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::{
        cell::RefCell,
        num::NonZero,
        slice,
        sync::{
            Mutex,
            atomic::{AtomicUsize, Ordering},
        },
        thread,
    };

    use isa_spec::instruction_semantics::{Effect, Register, constant, fixed_register};
    use prover::Method;
    use rules::test::{Failure, Inputs, Notice};

    use super::*;
    use crate::{
        common::{LIMIT, folder, model, model_within},
        log::Reason,
    };

    const ADD: &str = "select add\n  (add $a $b)\n  ADD rd=$dst ra=$a rb=$b";
    const SUB: &str = "select sub\n  (sub $a $b)\n  SUB rd=$dst ra=$a rb=$b";
    const WRONG: &str = "select or\n  (or $a $b)\n  XOR rd=$dst ra=$a rb=$b";

    /// Here, the result of a rule with several instructions can be in `sp`.
    pub(crate) fn arm() -> &'static TargetModel<'static> {
        let machine = Box::leak(Box::new(isa_arm::machine()));
        let abi = Box::leak(Box::new(isa_arm::abi::aapcs32()));
        Box::leak(Box::new(TargetModel::derive(machine, abi).unwrap()))
    }

    /// Counts how many threads do something at the same time.
    #[derive(Default)]
    pub(crate) struct AtOnce {
        now: AtomicUsize,
        highest: AtomicUsize,
    }

    impl AtOnce {
        pub(crate) fn during<T>(&self, act: impl FnOnce() -> T) -> T {
            let now = self.now.fetch_add(1, Ordering::SeqCst) + 1;
            self.highest.fetch_max(now, Ordering::SeqCst);
            let result = act();
            self.now.fetch_sub(1, Ordering::SeqCst);
            result
        }

        pub(crate) fn highest(&self) -> usize {
            self.highest.load(Ordering::SeqCst)
        }
    }

    fn proved<'m>(model: &'m TargetModel<'m>, text: &str) -> ProvedRule<'m> {
        prove(&marked(model, text), LIMIT).0.ok().expect(text)
    }

    fn marked<'m>(model: &'m TargetModel<'m>, text: &str) -> Marked<'m> {
        Marked::new(model, text, LIMIT).ok().expect(text)
    }

    fn settings(proof_limit: Duration) -> Settings {
        Settings::new(proof_limit)
    }

    fn texts(rules: &Rules) -> Vec<String> {
        rules.views().map(|view| view.text.into()).collect()
    }

    /// Every repetition proves a fact with the method that worked, as the stored proof says.
    #[test]
    fn a_proved_rule_has_the_methods_of_its_facts() {
        let model = model("toymin");
        let steps = "proof add\n  fact same $x\n    (eq $x $x)\n  use same $a\n";
        let steps = InSteps {
            proof: steps::proofs(model, steps).unwrap().remove(0),
            settings: StepSettings::default(),
        };
        assert_eq!(steps.proof.facts[0].method, None);
        let marked = Marked::with(model, ADD, Some(steps), |_| Ok(None));
        let times = Times {
            bits: Some(Duration::from_secs(60)),
            whole_numbers: Some(Duration::from_millis(20)),
        };
        let asked = (Ok(Inputs::default()), Answer::Proved, Times::default());
        let facts = vec![("same".into(), times)];
        let proved = prove_with(&marked.ok().unwrap(), |_| Ok((asked, facts))).0;
        let ProvedRule(marked, _, stored) = proved.ok().unwrap();
        let proof = marked.steps.unwrap().proof;
        assert_eq!(proof.facts[0].method, Some(steps::Method::WholeNumbers));
        assert_eq!(stored.unwrap().proof(model, &marked.rule), Ok(proof));
    }

    #[test]
    fn only_a_proof_is_a_proof() {
        let marked = marked(model("toymin"), ADD);
        let answer = |answer: Result<Answer, String>| {
            let decision = answer.map(|answer| (Ok(Inputs::default()), answer, Times::default()));
            prove_with(&marked, |_| Ok((decision?, vec![]))).0.err()
        };
        let text = || "text".to_owned();
        assert_eq!(answer(Ok(Answer::Proved)), None);
        let wrong = Some(NotProved::Wrong(text()));
        assert_eq!(answer(Ok(Answer::Wrong(text()))), wrong);
        let unknown = Some(NotProved::Unknown(text()));
        assert_eq!(answer(Ok(Answer::Unknown("text".into()))), unknown);
        let unsupported = Some(NotProved::Unsupported(text()));
        assert_eq!(answer(Ok(Answer::Unsupported(text()))), unsupported);
        assert_eq!(answer(Err(text())), Some(NotProved::Error(text())));
        let both = "one is wrong, so the random tester or the prover has a mistake".to_owned();
        let contradicted = Some(NotProved::Contradicted(both.clone()));
        assert_eq!(answer(Err(both)), contradicted);
        for (why, reason) in [
            (NotProved::Wrong(text()), Reason::Wrong),
            (NotProved::Unknown(text()), Reason::Unknown),
            (NotProved::Unsupported(text()), Reason::Unsupported),
            (NotProved::Error(text()), Reason::ProofError),
            (NotProved::Contradicted(text()), Reason::ProofError),
        ] {
            assert_eq!(Reason::from(&why), reason);
        }

        let crashed = prove_with(&marked, |_| panic!("a crash for a test"))
            .0
            .err();
        assert_eq!(crashed, Some(NotProved::Error("the prover crashed".into())));
        // Other things that random inputs show are only for the log.
        let tested = Err(Failure::Error("stuck".into()));
        let times = Times {
            bits: Some(Duration::from_millis(1500)),
            whole_numbers: Some(Duration::from_millis(20)),
        };
        let (result, proof) =
            prove_with(&marked, |_| Ok(((tested, Answer::Proved, times), vec![])));
        assert!(
            result.is_ok() && proof.tested.contains("stuck"),
            "{proof:?}"
        );
        // So are the method and both times, and why there is no answer.
        let mut solver = Solver {
            method: Some(Method::WholeNumbers),
            bits_milliseconds: Some(1500),
            whole_numbers_milliseconds: Some(20),
            open: None,
        };
        assert_eq!((&*proof.rule, &proof.solver), ("add", &solver));
        let open = Open {
            reason: "after 60s with bits".into(),
            for_agents: "late".into(),
        };
        let answer = Answer::Unknown(open.clone());
        let (result, proof) = prove_with(&marked, |_| {
            Ok(((Ok(Inputs::default()), answer, times), vec![]))
        });
        assert_eq!(result.err(), Some(NotProved::Unknown(open.for_agents)));
        solver.open = Some(open.reason);
        assert_eq!(proof.solver, solver);
        // An agent hears about this one, whatever the answer is.
        let notice = Notice::OnlyNearItsNumbers {
            near: 1000,
            others: 0,
            skipped: 5000,
        };
        for answer in [Answer::Proved, Answer::Unknown("text".into())] {
            let inputs = Inputs {
                notices: vec![notice.clone()],
                ..Default::default()
            };
            let proof = prove_with(&marked, |_| Ok(((Ok(inputs), answer, times), vec![]))).1;
            assert_eq!(proof.only_near, Some(notice.to_string()));
        }
    }

    /// Q308 and Q319.
    #[test]
    fn only_sure_answers_contradict_each_other() {
        let of = |answer: &str, more: &str| -> StackPointer {
            let text = format!(r#"{{"rule":"r","answer":"{answer}"{more},"solver":{{}}}}"#);
            serde_json::from_str(&text).unwrap()
        };
        let unsupported = r#","is_unsupported":true"#;
        // An old log only has "no".
        let [yes, no, late] = ["yes", "no", "timed_out"].map(|answer| of(answer, ""));
        let unsupported = of("no", unsupported);
        assert!(yes.contradicts(&no) && no.contradicts(&yes));
        for other in [&yes, &no, &late, &unsupported] {
            assert!(!other.contradicts(other));
            for unsure in [&late, &unsupported] {
                assert!(!other.contradicts(unsure) && !unsure.contradicts(other));
            }
        }
    }

    /// Two calls can ask about the same rule at the same time, under other names, before the
    /// log has any of the answers.
    #[test]
    fn answers_about_the_same_rule_are_compared_before_they_are_in_the_log() {
        let model = model("toymin");
        let mark = |text: &str, answer: Answer| {
            let answer = Some((answer, Times::default()));
            Marked::with(model, text, None, |_| Ok(answer))
                .ok()
                .unwrap()
        };
        let wrong = || Answer::Wrong("text".into());
        let renamed = ADD.replace("select add", "select other");
        let mut answers = Answers::default();
        for marked in [
            mark(ADD, Answer::Proved),
            mark(&renamed, Answer::Proved),
            mark(&renamed, Answer::Unsupported("text".into())),
            mark(ADD, Answer::Unknown("text".into())),
            mark(SUB, wrong()),
        ] {
            assert_eq!(answers.add_new(&New::stack_pointer(&marked).unwrap()), None);
        }
        let other = mark(&renamed, wrong());
        let other = New::stack_pointer(&other).unwrap();
        let why = answers.against(&other).unwrap();
        assert_eq!((&why.rule, &why.earlier), (&renamed, &None));
        assert!(why.reason.contains("`yes` before, and now `no: "));
        assert!(why.reason.contains("the rule `other`"), "{}", why.reason);
        // As soon as the log has the first one, the line is known.
        let questions = Questions {
            stack_pointer: vec![mark(ADD, Answer::Proved).question().unwrap()],
            ..Questions::default()
        };
        answers.add(model, 7, &Event::ProvedAgain(questions));
        assert_eq!(answers.add_new(&other).unwrap().earlier.unwrap().line, 7);
    }

    /// The line is the last proof of exactly this rule, whatever its name is. If the prover
    /// contradicts itself in one answer, none of the two sides is in the log.
    #[test]
    fn only_an_answer_of_the_log_is_the_earlier_one() {
        let model = model("toymin");
        let renamed = ADD.replace("select add", "select other");
        let mut answers = Answers::default();
        let proofs = [
            (ADD, Some(Verdict::Proved)),
            (&renamed, Some(Verdict::Proved)),
            (ADD, None),
            (SUB, Some(Verdict::Proved)),
        ];
        for (number, (text, answer)) in (0..).zip(proofs) {
            let proof = Proof {
                rule: "add".into(),
                text: Some(text.into()),
                answer,
                ..Proof::default()
            };
            let questions = Questions {
                proofs: vec![proof],
                ..Questions::default()
            };
            answers.add(model, number, &Event::ProvedAgain(questions));
        }
        let earlier = |text: &str, why| {
            let rule = marked(model, text).rule;
            let NotAgain::Wrong(all) = unproved_again(&answers, &rule, text, why) else {
                panic!("it is wrong");
            };
            let [why] = &all[..] else { panic!("{all:?}") };
            let line = why.earlier.as_ref().map(|earlier| earlier.line);
            assert_eq!(why.reason.contains("The earlier answer is"), line.is_some());
            line
        };
        let wrong = || NotProved::Wrong("text".into());
        assert_eq!(earlier(ADD, wrong()), Some(1));
        assert_eq!(earlier(SUB, wrong()), Some(3));
        let other = SUB.replace("(sub $a $b)", "(sub $b $a)");
        assert_eq!(earlier(&other, wrong()), None);
        assert_eq!(earlier(ADD, NotProved::Contradicted("both".into())), None);
    }

    /// An old log does not say whether a rule that the search left out was proved.
    #[test]
    fn a_left_out_rule_of_an_old_log_has_no_answer() {
        let model = model("toymin");
        let line = serde_json::json!({ "number": 0, "milliseconds": 0, "event": {
            "search_checked": {
                "left_out": [{ "rule": ADD, "reason": "text" }],
                "proofs": [{ "rule": "add", "milliseconds": 0, "tested": "" }],
                "proof_seconds": 1.0,
                "milliseconds": 0,
            },
        } });
        let answers = Answers::read(model, &[serde_json::from_value(line).unwrap()]);
        let rule = marked(model, ADD).rule;
        for result in [Ok(()), Err(NotProved::Wrong("text".into()))] {
            let new = New::rule(&rule, ADD, &result).unwrap();
            assert_eq!(answers.against(&new), None);
        }
    }

    /// Only `Unknown` is a lack of time, and a rule without an answer never counts as one
    /// that may move the stack pointer.
    #[test]
    fn an_answer_about_the_stack_pointer_is_no_proof() {
        // Writes it twice, so this is asked.
        const TWICE: &str = "select twice\n  (add sp #c) -> sp\n  ADDI rd=sp ra=sp imm=c\n  \
                             ADDI rd=sp ra=sp imm=0";
        let model = model("toymin");
        let times = Times {
            bits: Some(Duration::from_millis(7)),
            whole_numbers: None,
        };
        let mark = |answer: Result<Option<Answer>, String>| {
            Marked::with(model, TWICE, None, |_| {
                Ok(answer?.map(|answer| (answer, times)))
            })
        };
        let open = Open {
            reason: "after 60s with bits".into(),
            for_agents: "text".into(),
        };
        let text = || "text".to_owned();
        for (answer, moves_sp, logged, start) in [
            (None, Known::MustNot, None, None),
            (Some(Answer::Proved), Known::May, Some(MovesSp::Yes), None),
            (
                Some(Answer::Wrong(text())),
                Known::MustNot,
                Some(MovesSp::No),
                Some("no: "),
            ),
            (
                Some(Answer::Unsupported(text())),
                Known::MustNot,
                Some(MovesSp::No),
                Some("no: "),
            ),
            (
                Some(Answer::Unknown(open.clone())),
                Known::Unknown,
                Some(MovesSp::TimedOut),
                Some("no answer in time: "),
            ),
        ] {
            let is_late = logged == Some(MovesSp::TimedOut);
            let is_unsupported = matches!(answer, Some(Answer::Unsupported(_)));
            let marked = mark(Ok(answer)).ok().unwrap();
            // The log has more than the agent gets.
            let expected = logged.map(|answer| StackPointer {
                rule: "twice".into(),
                text: Some(TWICE.into()),
                answer,
                is_unsupported,
                solver: Solver {
                    method: Some(Method::Bits),
                    bits_milliseconds: Some(7),
                    whole_numbers_milliseconds: None,
                    open: is_late.then(|| open.reason.clone()),
                },
            });
            assert_eq!(marked.question(), expected);
            assert_eq!(marked.rule().moves_sp, Some(moves_sp));
            assert_eq!(marked.is_late(), is_late);
            let shown = marked.stack_pointer();
            assert_eq!(shown.is_some(), start.is_some(), "{shown:?}");
            if let Some(shown) = shown {
                assert!(shown.starts_with(start.unwrap()) && shown.contains("text"));
                assert!(!shown.contains("60s"), "{shown}");
            }
            // The proof does not depend on any of these answers.
            let (proved, _) = prove_with(&marked, |rule| {
                assert_eq!(rule, &RuleSet::parse(model, TWICE).unwrap().rules[0]);
                Ok((
                    (Ok(Inputs::default()), Answer::Unknown("text".into()), times),
                    vec![],
                ))
            });
            assert_eq!(proved.err(), Some(NotProved::Unknown(text())));
        }
        assert_eq!(mark(Err(text())).err(), Some(NotProved::Error(text())));
        let both = "one is wrong, so the random tester or the prover has a mistake".to_owned();
        let contradicted = Some(NotProved::Contradicted(both.clone()));
        assert_eq!(mark(Err(both)).err(), contradicted);
        let crashed = Marked::with(model, TWICE, None, |_| panic!("a crash for a test")).err();
        assert_eq!(crashed, Some(NotProved::Error("the prover crashed".into())));
        // One step needs no answer, so there is nothing to say.
        let once = Marked::with(model, ADD, None, |_| Ok(None)).ok().unwrap();
        assert_eq!(
            (once.rule().moves_sp, once.stack_pointer()),
            (Some(Known::May), None)
        );
    }

    /// The log says nothing about the rule, which the run has under two names. So only the two
    /// new answers show that one is wrong.
    #[test]
    fn two_new_answers_are_compared_with_each_other() {
        let model = model("toymin");
        let renamed = ADD.replace("select add", "select again");
        let line = Line {
            number: 3,
            milliseconds: 0,
            event: Event::Changed(Change {
                places: vec![],
                steps: BTreeMap::new(),
                call: 2,
                removed: vec![],
                added: vec![ADD.into(), renamed.clone()],
            }),
        };
        let restore = |other: Answer| {
            let mut answers = Answers::default();
            let restored = Rules::restore_with(
                &KnownCases::new(model),
                slice::from_ref(&line),
                &mut answers,
                &settings(LIMIT),
                |text, _, _| {
                    let answer = match text == ADD {
                        true => Answer::Proved,
                        false => other.clone(),
                    };
                    Marked::with(model, text, None, |_| Ok(Some((answer, Times::default()))))
                },
            );
            restored.err()
        };
        assert_eq!(restore(Answer::Proved), None);
        let Some(NotAgain::Wrong(all)) = restore(Answer::Wrong("text".into())) else {
            panic!("the answers contradict each other");
        };
        let [why] = &all[..] else { panic!("{all:?}") };
        assert_eq!((&why.rule, why.about()), (&renamed, About::StackPointer));
        assert_eq!(why.earlier, None);
        assert!(why.reason.contains("`yes` before, and now `no: "));
    }

    /// The file with the proofs then has the new answer, as the log does.
    #[test]
    fn a_new_proof_replaces_the_old_answer() {
        let model = model("toymin");
        let times = Times {
            bits: None,
            whole_numbers: Some(Duration::from_millis(7)),
        };
        let (old, _) = prove_with(&marked(model, ADD), |_| {
            Ok(((Ok(Inputs::default()), Answer::Proved, times), vec![]))
        });
        let mut rules = Rules::new(model);
        rules.replace(0, &[], vec![old.ok().unwrap()]).unwrap();
        let stored = |rules: &Rules| {
            let entries = rules.entries(|_| Ok(Origin::HandWritten)).unwrap();
            entries[0].answer.clone()
        };
        let (again, questions) = rules.prove_again(&settings(LIMIT)).unwrap();
        assert_eq!(questions.proofs[0].solver.method, Some(Method::Bits));
        let new = proofs::Answer::new(&Ok(proved(model, ADD).1), None).unwrap();
        assert_eq!(stored(&again), new);
        assert_ne!(stored(&rules), new);
    }

    /// Q440: also with more processors, no more rules than this are proved at once.
    #[test]
    fn proves_few_rules_at_once_when_a_run_continues() {
        let model = model("toymin");
        let added = (0..12).map(|index| ADD.replacen("add", &format!("add{index}"), 1));
        let line = Line {
            number: 3,
            milliseconds: 0,
            event: Event::Changed(Change {
                places: vec![],
                steps: BTreeMap::new(),
                call: 2,
                removed: vec![],
                added: added.collect(),
            }),
        };
        for most in [1, 2] {
            let mut settings = settings(LIMIT);
            settings.proofs_at_once = NonZero::new(most).unwrap();
            let count = AtOnce::default();
            let lines = slice::from_ref(&line);
            let restored = Rules::restore_with(
                &KnownCases::new(model),
                lines,
                &mut Answers::default(),
                &settings,
                |text, _, limit| count.during(|| Marked::new(model, text, limit)),
            );
            assert_eq!(restored.ok().unwrap().0.views().count(), 12);
            assert!(count.highest() <= most, "{} with {most}", count.highest());
        }
    }

    /// Q184: when a run continues, this question gets more time as a proof does.
    #[test]
    fn asks_about_the_stack_pointer_again() {
        let model = model("toymin");
        let line = Line {
            number: 3,
            milliseconds: 0,
            event: Event::Changed(Change {
                places: vec![],
                steps: BTreeMap::new(),
                call: 2,
                removed: vec![],
                added: vec![ADD.into(), SUB.into()],
            }),
        };
        let mut settings = settings(LIMIT);
        settings.stack_pointer_limit = Duration::from_secs(1);
        let try_with = |sub: &str, enough: u64, why: Option<fn(String) -> NotProved>| {
            let limits = Mutex::new(vec![]);
            let mut line = line.clone();
            if let Event::Changed(change) = &mut line.event {
                change.added[1] = sub.into();
            }
            let rules = Rules::restore_with(
                &KnownCases::new(model),
                &[line],
                &mut Answers::default(),
                &settings,
                |text, _, limit| {
                    if text == ADD {
                        return Marked::new(model, text, limit);
                    }
                    limits.lock().unwrap().push(limit.as_secs());
                    if let Some(why) = why {
                        return Err(why("text".into()));
                    }
                    Marked::with(model, text, None, |_| {
                        let answer = match limit.as_secs() >= enough {
                            true => Answer::Proved,
                            false => Answer::Unknown("late".into()),
                        };
                        Ok(Some((answer, Times::default())))
                    })
                },
            );
            (rules, limits.into_inner().unwrap())
        };
        let try_until = |enough, why| try_with(SUB, enough, why);
        // The answers in the log, by rule.
        let logged = |questions: Questions| {
            let proofs = questions.proofs.into_iter();
            assert_eq!(
                Vec::from_iter(proofs.map(|proof| (proof.rule, proof.solver.method))),
                ["add", "sub"].map(|name| (name.to_owned(), Some(Method::Bits)))
            );
            let answers = questions.stack_pointer.into_iter();
            Vec::from_iter(answers.map(|question| (question.rule, question.answer)))
        };
        for (enough, expected) in [(1, vec![1]), (2, vec![1, 2]), (4, vec![1, 2, 4])] {
            let (rules, limits) = try_until(enough, None);
            assert_eq!(limits, expected);
            let (rules, questions) = rules.unwrap_or_else(|why| panic!("{why:?}"));
            assert_eq!(logged(questions), [("sub".into(), MovesSp::Yes)]);
            let marked = rules.marked();
            assert!(
                marked
                    .iter()
                    .all(|marked| marked.rule().moves_sp == Some(Known::May))
            );
        }
        // Q198: no entry depends on this rule, so the run continues. It still counts as one
        // that may not move the stack pointer.
        let (rules, limits) = try_until(5, None);
        assert_eq!(limits, [1, 2, 4]);
        let (rules, questions) = rules.unwrap_or_else(|why| panic!("{why:?}"));
        assert_eq!(logged(questions), [("sub".into(), MovesSp::TimedOut)]);
        assert_eq!(rules.marked()[1].rule().moves_sp, Some(Known::Unknown));
        // An entry depends on this one.
        const LOWER: &str = "select sub\n  (add $a #c)\n  ADDI rd=$dst ra=$a imm=c";
        let (rules, limits) = try_with(LOWER, 5, None);
        let Err(NotAgain::Unproved(error)) = rules else {
            panic!("the run must not continue");
        };
        assert_eq!(limits, [1, 2, 4]);
        assert!(
            error.contains("four times the limit: `sub`. These entries depend"),
            "{error}"
        );
        let (rules, limits) = try_until(5, Some(NotProved::Contradicted));
        let Err(NotAgain::Wrong(why)) = rules else {
            panic!("the run must end");
        };
        assert_eq!(why.len(), 1);
        assert_eq!((&*why[0].rule, why[0].about()), (SUB, About::StackPointer));
        assert_eq!(limits, [1]);
        let (rules, limits) = try_until(5, Some(NotProved::Error));
        assert!(matches!(rules, Err(NotAgain::Unproved(_))) && limits == [1]);
    }

    #[test]
    fn proves_what_the_text_says() {
        let model = model("toymin");
        let rule = proved(model, ADD);
        let mut expected = RuleSet::parse(model, ADD).unwrap().rules.remove(0);
        expected.moves_sp = Some(Known::May);
        assert_eq!((&*rule.0.text, rule.0.rule()), (ADD, &expected));

        let answer = |text: &str, limit| {
            let proved = Marked::new(model, text, limit).and_then(|marked| prove(&marked, limit).0);
            proved.err().expect(text)
        };
        assert!(matches!(answer(WRONG, LIMIT), NotProved::Wrong(_)));
        assert!(matches!(answer(ADD, Duration::ZERO), NotProved::Unknown(_)));
        for text in ["", "select add", &format!("{ADD}\n{WRONG}")] {
            assert!(matches!(answer(text, LIMIT), NotProved::Error(_)), "{text}");
        }
    }

    #[test]
    fn changes_everything_or_nothing() {
        // The same instructions, but another target.
        let [model, other] = [model("toymin"), model("toymin")];
        let folder = folder("changes");
        let (mut log, _) = Log::open(&folder).unwrap();
        let mut rules = Rules::new(model);
        rules
            .commit(0, 7, &[], vec![proved(model, ADD)], &mut log)
            .unwrap();
        assert_eq!((texts(&rules), rules.version()), (vec![ADD.to_owned()], 1));

        let name = |name: &str| vec![name.to_owned()];
        let refused: [(u64, Vec<String>, Vec<ProvedRule>); 5] = [
            (0, vec![], vec![proved(model, SUB)]),
            (1, vec![], vec![proved(other, SUB)]),
            (1, vec![], vec![proved(model, SUB), proved(model, ADD)]),
            (1, name("sub"), vec![proved(model, SUB)]),
            (1, [name("add"), name("add")].concat(), vec![]),
        ];
        for (index, (version, removed, added)) in refused.into_iter().enumerate() {
            let answer = rules.commit(version, 8, &removed, added, &mut log);
            assert_eq!(
                matches!(answer, Err(NotChanged::Outdated)),
                index == 0,
                "{answer:?}"
            );
            assert!(answer.is_err(), "{index}");
            assert_eq!((texts(&rules), rules.version()), (vec![ADD.to_owned()], 1));
        }

        rules
            .commit(1, 9, &name("add"), vec![proved(model, SUB)], &mut log)
            .unwrap();
        assert_eq!(texts(&rules), [SUB]);
        drop(log);
        let (_, lines) = Log::open(&folder).unwrap();
        assert_eq!(lines.len(), 2);
        let (restored, _) = Rules::restore(
            &KnownCases::new(model),
            &lines,
            &mut Answers::default(),
            &settings(LIMIT),
        )
        .unwrap();
        assert_eq!(
            (texts(&restored), restored.version()),
            (vec![SUB.to_owned()], 2)
        );
    }

    /// Without the log, nobody could prove the rules again.
    #[test]
    fn a_change_that_is_not_in_the_log_does_not_happen() {
        let model = model("toymin");
        let mut log = Log::broken(&folder("broken"));
        let mut rules = Rules::new(model);
        let answer = rules.commit(0, 7, &[], vec![proved(model, ADD)], &mut log);
        assert!(matches!(answer, Err(NotChanged::Refused(_))), "{answer:?}");
        assert_eq!((rules.views().count(), rules.version()), (0, 0));
    }

    #[test]
    fn a_log_proves_nothing() {
        let model = model("toymin");
        let line = |added: &[&str]| Line {
            number: 3,
            milliseconds: 0,
            event: Event::Changed(Change {
                places: vec![],
                steps: BTreeMap::new(),
                call: 2,
                removed: vec![],
                added: added.iter().map(|text| (*text).into()).collect(),
            }),
        };
        let restore = |added: &[&str], limit| {
            Rules::restore(
                &KnownCases::new(model),
                &[line(added)],
                &mut Answers::default(),
                &settings(limit),
            )
            .err()
        };
        assert_eq!(restore(&[ADD, SUB], LIMIT), None);
        for (added, limit, message) in [
            (&[ADD][..], Duration::ZERO, "`add` was proved before"),
            (&["select add"], LIMIT, "line 4 of the log"),
            (&[ADD, ADD], LIMIT, "already a rule named `add`"),
        ] {
            let Some(NotAgain::Unproved(error)) = restore(added, limit) else {
                panic!("{message}");
            };
            assert!(error.contains(message), "{error}");
        }
        let Some(NotAgain::Wrong(error)) = restore(&[ADD, WRONG], LIMIT) else {
            panic!("a wrong rule is a serious mistake");
        };
        let [error] = &error[..] else {
            panic!("only one of them is wrong: {error:?}");
        };
        assert_eq!(error.rule, WRONG);
        assert!(
            error.reason.starts_with("SERIOUS MISTAKE: the rule `or`"),
            "{error:?}"
        );

        let mut rules = Rules::new(model);
        let prove_again = |rules: &Rules, limit| {
            let proved = rules.prove_again(&settings(limit));
            proved.map(|(rules, questions)| (rules.text(), questions.proofs.len()))
        };
        assert_eq!(prove_again(&rules, LIMIT), Ok(("\n".into(), 0)));
        let added = vec![proved(model, ADD), proved(model, SUB)];
        rules.replace(0, &[], added).unwrap();
        let both = format!("{ADD}\n\n{SUB}\n");
        assert_eq!(prove_again(&rules, LIMIT), Ok((both, 2)));
        let late = prove_again(&rules, Duration::ZERO);
        assert!(matches!(late, Err(NotAgain::Unproved(_))), "{late:?}");
    }

    /// The proofs end in another order, and the log and the rules still have that of the
    /// change. Of two equal errors, the first in this order counts.
    #[test]
    fn proofs_at_the_same_time_keep_the_order() {
        let model = model("toymin");
        let texts: Vec<_> = (0..8)
            .map(|index| ADD.replacen("add", &format!("add{index}"), 1))
            .collect();
        let restore = |unknown: &[usize]| {
            let line = Line {
                number: 3,
                milliseconds: 0,
                event: Event::Changed(Change {
                    places: vec![],
                    steps: BTreeMap::new(),
                    call: 2,
                    removed: vec![],
                    added: texts.clone(),
                }),
            };
            Rules::restore_with(
                &KnownCases::new(model),
                &[line],
                &mut Answers::default(),
                &settings(LIMIT),
                |text, _, _| {
                    let index = texts.iter().position(|other| other == text).unwrap();
                    thread::sleep(Duration::from_millis(50 * (8 - index as u64)));
                    match unknown.contains(&index) {
                        true => Err(NotProved::Error("text".into())),
                        // Without this answer, there is no question about this rule.
                        false => Marked::with(model, text, None, |_| {
                            Ok(Some((Answer::Proved, Times::default())))
                        }),
                    }
                },
            )
        };
        let names: Vec<_> = (0..8).map(|index| format!("add{index}")).collect();
        let of = |questions: Questions| -> Vec<_> {
            let proofs = questions.proofs.into_iter();
            proofs.map(|proof| proof.rule).collect()
        };
        let (rules, questions) = restore(&[]).unwrap_or_else(|why| panic!("{why:?}"));
        let restored: Vec<_> = rules.views().map(|view| view.text.to_owned()).collect();
        assert_eq!(restored, texts);
        let asked = questions.stack_pointer.iter().map(|asked| &asked.rule);
        assert!(asked.eq(&names));
        assert_eq!(of(questions), names);
        let (rules, questions) = rules
            .prove_again(&settings(LIMIT))
            .unwrap_or_else(|why| panic!("{why:?}"));
        assert_eq!(rules.text(), texts.join("\n\n") + "\n");
        assert_eq!(of(questions), names);

        let Err(NotAgain::Unproved(error)) = restore(&[2, 5]) else {
            panic!("a rule without a proof must not be there");
        };
        assert!(error.contains("`add2`"), "{error}");
    }

    /// An earlier rule without an answer must not hide a serious mistake.
    #[test]
    fn a_wrong_rule_comes_before_one_that_is_late() {
        let model = model("toymin");
        // More rules than processors, so that the wrong one does not start before the first
        // one has failed.
        let count = 4 * thread::available_parallelism().map_or(1, |count| count.get());
        let mut added: Vec<_> = (0..count)
            .map(|index| ADD.replacen("add", &format!("add{index}"), 1))
            .collect();
        added.push(WRONG.into());
        let line = Line {
            number: 3,
            milliseconds: 0,
            event: Event::Changed(Change {
                places: vec![],
                steps: BTreeMap::new(),
                call: 2,
                removed: vec![],
                added: added.clone(),
            }),
        };
        // Random inputs show that it is wrong, so it needs no time of the solver.
        let restored = Rules::restore(
            &KnownCases::new(model),
            &[line],
            &mut Answers::default(),
            &settings(Duration::ZERO),
        );
        let Err(NotAgain::Wrong(why)) = restored else {
            panic!("a wrong rule is a serious mistake");
        };
        let is_named = |why: &[Contradiction]| matches!(why, [why] if why.rule == WRONG);
        assert!(is_named(&why), "{why:?}");

        // The same at the end of a run. Only a test can get a wrong rule into one.
        let mut rules = Rules::new(model);
        let added = added.iter().map(|text| {
            let proved = || {
                Ok((
                    (Ok(Inputs::default()), Answer::Proved, Times::default()),
                    vec![],
                ))
            };
            prove_with(&marked(model, text), |_| proved()).0.unwrap()
        });
        rules.replace(0, &[], added.collect()).unwrap();
        let why = rules.prove_again(&settings(Duration::ZERO)).err().unwrap();
        assert!(matches!(why, NotAgain::Wrong(why) if is_named(&why)));
    }

    /// A rule whose question about the stack pointer has no answer.
    pub(crate) fn late<'m>(model: &'m TargetModel<'m>, text: &str) -> Marked<'m> {
        let answer = (Answer::Unknown("time".into()), Times::default());
        Marked::with(model, text, None, |_| Ok(Some(answer)))
            .ok()
            .expect(text)
    }

    /// Q184 and Q198: only entries that depend on a late rule stop a run, however they
    /// depend on it. The error names only the rules that matter.
    #[test]
    fn a_run_stops_for_entries_that_depend_on_a_late_rule() {
        const LOWER: &str = "adding -8 to `r14`";
        let named = "select named\n  (add sp #c) -> sp\n  ADDI rd=sp ra=sp imm=c";
        let or = "select or\n  (or $a $b)\n  OR rd=$dst ra=$a rb=$b";
        let model = model("toymin");
        assert_eq!(
            no_answer_again(
                &KnownCases::new(model),
                &[marked(model, ADD), late(model, or)]
            ),
            None
        );

        let both = [late(model, or), late(model, named)];
        let error =
            no_answer_again(&KnownCases::new(model), &both).expect("an entry needs `named`");
        assert!(
            error.contains(LOWER) && error.contains("`named`"),
            "{error}"
        );
        assert!(!error.contains("`or`"), "{error}");

        // The late rule has another operation, and only a rewrite leads to it.
        let rewrite = "rewrite by_sub\n  (add $a #c)\n  (sub $a #(-c))";
        let sub = "select lower\n  (sub sp #c) -> sp\n  ADDI rd=sp ra=sp imm=-c";
        let through = [marked(model, rewrite), late(model, sub)];
        let error =
            no_answer_again(&KnownCases::new(model), &through).expect("an entry needs `lower`");
        assert!(
            error.contains(LOWER) && error.contains("`lower`"),
            "{error}"
        );
    }

    /// Then an entry could depend on the late rule.
    #[test]
    fn a_run_stops_if_nobody_knows_which_entries_depend_on_a_late_rule() {
        let model = model_within("toymin", Duration::ZERO);
        let constant = "select constant\n  (value #c)\n  LUI rd=$high imm=zext(c >> 16, 16)\n  \
                        ORI rd=$dst ra=$high imm=c & 0xffff";
        let rules = [marked(model, constant), late(model, ADD)];
        let error =
            no_answer_again(&KnownCases::new(model), &rules).expect("the list is not known");
        assert!(error.contains("cannot say which entries"), "{error}");
    }

    #[test]
    fn tries_again_only_if_the_time_was_not_enough() {
        let model = model("toymin");
        let second = Duration::from_secs(1);
        let try_until = |enough: u64, why: fn(String) -> NotProved| {
            let limits = RefCell::new(vec![]);
            let (rule, _) = prove_longer(second, |limit| {
                limits.borrow_mut().push(limit.as_secs());
                match limit.as_secs() >= enough {
                    true => prove(&marked(model, ADD), LIMIT),
                    false => (Err(why("text".into())), Proof::default()),
                }
            });
            let error = rule.err().map(|why| unproved("add", ADD, why));
            (error, limits.into_inner())
        };
        assert_eq!(try_until(1, NotProved::Unknown), (None, vec![1]));
        assert_eq!(try_until(3, NotProved::Unknown), (None, vec![1, 2, 4]));
        let (error, limits) = try_until(5, NotProved::Unknown);
        assert!(matches!(error, Some(NotAgain::Unproved(_))) && limits == [1, 2, 4]);
        for why in [NotProved::Wrong, NotProved::Contradicted] {
            let (error, limits) = try_until(2, why);
            assert!(matches!(error, Some(NotAgain::Wrong(why)) if why[0].rule == ADD));
            assert_eq!(limits, [1]);
        }
        for why in [NotProved::Error, NotProved::Unsupported] {
            let (error, limits) = try_until(2, why);
            assert!(matches!(error, Some(NotAgain::Unproved(_))) && limits == [1]);
        }
    }

    fn logged(text: &str) -> Logged {
        Logged {
            name: "any".into(),
            text: text.into(),
            steps: None,
            call: 0,
            number: 0,
            changed: 0,
        }
    }

    /// Q569: another answer in the log about the stack pointer still counts for a wrong rule.
    #[test]
    fn a_contradiction_about_the_stack_pointer_is_no_refusal() {
        let model = arm();
        // It adds too much, and copies `$a` to the result first.
        let text = "select lower\n  (add $a #c)\n  if c < 0\n  CMP_R rn=$a rm=$a\n  \
                    SUB_I_COND rd=$a -> $dst rn=$a imm=-c cond=ne";
        let refused = |said: &str| {
            let line = serde_json::json!({ "number": 0, "milliseconds": 0, "event": { "proved_again": {
                "proofs": [],
                "stack_pointer": [{ "rule": "lower", "text": text, "answer": said, "solver": {} }],
            } } });
            let answers = Answers::read(model, &[serde_json::from_value(line).unwrap()]);
            refused_now(model, &logged(text), &answers, &settings(LIMIT))
        };
        // Today it is `yes`, because the second instruction never happens.
        assert!(refused("yes").is_some());
        assert_eq!(refused("no"), None);
    }

    /// Q569: nobody knows whether such a rule is wrong.
    #[test]
    fn an_unsupported_rule_is_no_refusal() {
        let mut all = toy_isas::all().into_iter();
        let (mut machine, abi) = all.find(|(machine, _)| machine.name == "toymin").unwrap();
        // LLVM can have another value in this register.
        let effect = Effect::write_register(fixed_register(Register(5), 4), constant(0, 32));
        let mut instructions = machine.isa.instructions.iter_mut();
        let add = instructions.find(|one| one.name == "add").unwrap();
        add.effects.push(effect);
        let changed = TargetModel::derive(&machine, &abi).unwrap();
        let answer = prove(&marked(&changed, ADD), LIMIT).0.err();
        assert!(
            matches!(answer, Some(NotProved::Unsupported(_))),
            "{answer:?}"
        );
        let refused = |model: &TargetModel, text: &str| {
            refused_now(model, &logged(text), &Answers::default(), &settings(LIMIT))
        };
        assert_eq!(refused(&changed, ADD), None);
        assert!(refused(model("toymin"), WRONG).is_some());
    }

    #[test]
    fn new_rules_take_the_place_of_old_ones() {
        let exchange = |removed: &str, added: &str| {
            let words = |text: &str| text.split_whitespace().map(String::from).collect();
            let rules = exchange(words("a b c d"), |rule| rule, &words(removed), words(added));
            rules.map(|rules: Vec<String>| rules.join(" "))
        };
        for (removed, added, expected) in [
            ("", "x y", "a b c d x y"),
            ("b", "", "a c d"),
            ("b", "b", "a b c d"),
            ("b", "x y", "a x y c d"),
            ("d b", "x", "a x c"),
            ("b d", "x y", "a x y c"),
            ("a b c d", "d x", "d x"),
        ] {
            assert_eq!(exchange(removed, added), Ok(expected.into()), "{removed}");
        }
        for (removed, added) in [("x", ""), ("a a", ""), ("a", "b"), ("", "x x")] {
            assert!(exchange(removed, added).is_err(), "{removed} {added}");
        }
    }

    /// Every better rule stays where the worse one was, because the order can decide.
    #[test]
    fn better_rules_get_the_place_of_their_own_rule() {
        let exchange = |removed: &str, added: &str, places: &str| {
            let words = |text: &str| text.split_whitespace().map(String::from).collect();
            let rules = |text: &str| -> Vec<Logged> {
                let named = |name| Logged {
                    name,
                    ..logged(ADD)
                };
                let names: Vec<String> = words(text);
                names.into_iter().map(named).collect()
            };
            let (removed, places): (Vec<_>, Vec<_>) = (words(removed), words(places));
            let rules = exchange_in_places(rules("a b c d"), &removed, rules(added), &places);
            rules.map(|rules| {
                rules
                    .into_iter()
                    .map(|rule| rule.name)
                    .collect::<Vec<_>>()
                    .join(" ")
            })
        };
        for (removed, added, places, expected) in [
            ("d b", "x y", "d b", "a y c x"),
            // One new rule for two old ones.
            ("b d", "x", "b", "a x c"),
            ("b", "b", "b", "a b c d"),
        ] {
            assert_eq!(
                exchange(removed, added, places),
                Ok(expected.into()),
                "{removed}"
            );
        }
        for (removed, added, places) in [
            ("b", "x y", "b"),
            ("b", "x", "c"),
            ("b", "c", "b"),
            ("b d", "x x", "b d"),
            ("b z", "x", "b"),
            ("b", "x y", "b b"),
        ] {
            assert!(
                exchange(removed, added, places).is_err(),
                "{removed} {added} {places}"
            );
        }
    }
}
