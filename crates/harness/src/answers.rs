//! What the log of a run says about its rules already, to compare each new answer of the
//! prover with all earlier ones about the same rule (Q308).
//!
//! The same rule can be in several calls, and can have several names. So [`Answers`] compares
//! the rules themselves. It has only the answers about the stack pointer. Every new one goes
//! through [`Answers::add_new`], or through [`Answers::against`] when a run continues.
use std::collections::BTreeMap;

use model::TargetModel;
use rules::{Rule, RuleSet, test::About};
use search::Versions;

use crate::{
    log::{Contradiction, Earlier, Event, Line, StackPointer, word},
    proved::{Logged, Marked, contradiction, nameless, rules_after},
    tools::{Call, CheckArguments},
};

#[derive(Default)]
pub struct Answers {
    all: Vec<Answer>,
    /// What gives the answers from here on, see [`Event::Started`].
    prover: Option<Versions>,
    /// The [`nameless`] rule of each text, because reading one can need the solver. `None` if
    /// it is not a rule any more.
    rules: BTreeMap<String, Option<Rule>>,
}

struct Answer {
    /// Without its name, see [`nameless`].
    rule: Rule,
    answer: StackPointer,
    /// `None` until the log has it.
    logged: Option<Earlier>,
}

impl Answers {
    /// All answers in a log.
    pub fn read(model: &TargetModel, lines: &[Line]) -> Self {
        let mut answers = Self::default();
        for (index, line) in lines.iter().enumerate() {
            answers.add_with(model, line.number, &line.event, |name| {
                text_in_old_log(model, lines, index, name)
            });
        }
        answers
    }

    /// The answers in a new line of the log.
    pub fn add(&mut self, model: &TargetModel, number: u64, event: &Event) {
        self.add_with(model, number, event, |_| None);
    }

    fn add_with(
        &mut self,
        model: &TargetModel,
        number: u64,
        event: &Event,
        text_of: impl Fn(&str) -> Option<String>,
    ) {
        if let Event::Started { prover, .. } | Event::Continued { prover, .. } = event {
            self.prover.clone_from(prover);
        }
        let answers = event.questions().map(|all| &all.stack_pointer);
        for answer in answers.into_iter().flatten() {
            let text = answer.text.clone().or_else(|| text_of(&answer.rule));
            let rule = text.and_then(|text| {
                let read = |text: &String| match &RuleSet::parse(model, text).ok()?.rules[..] {
                    [rule] => Some(nameless(rule)),
                    _ => None,
                };
                self.rules.entry(text).or_insert_with_key(read).clone()
            });
            // Nobody can submit a rule again that this version cannot read.
            self.all.extend(rule.map(|rule| Answer {
                rule,
                answer: answer.clone(),
                logged: Some(Earlier {
                    line: number,
                    prover: self.prover.clone(),
                }),
            }));
        }
    }

    /// The contradiction if any earlier answer about this rule says something else. One
    /// without an answer in time between the two changes nothing. It names the last such line
    /// of the log, if there is one.
    pub fn against(&self, marked: &Marked) -> Option<Contradiction> {
        let now = marked.question()?;
        let rule = marked.nameless();
        let others = self.all.iter();
        let others = others.filter(|old| old.rule == rule && old.answer.contradicts(&now));
        let old = others.max_by_key(|old| old.logged.as_ref().map(|logged| logged.line))?;
        let both = format!(
            "whether its result may be in the stack pointer: `{}` before, and now `{}`",
            word(&old.answer.answer),
            marked.stack_pointer().unwrap_or_else(|| word(&now.answer))
        );
        let name = &marked.rule().name;
        let both = contradiction(About::StackPointer, name, marked.text(), &both);
        Some(match &old.logged {
            Some(logged) => both.against(logged.clone()),
            None => both,
        })
    }

    /// The same for an answer that the log does not have yet. Another call can get one about
    /// the same rule before that, so it is remembered at once.
    pub fn add_new(&mut self, marked: &Marked) -> Option<Contradiction> {
        let contradiction = self.against(marked);
        self.all.extend(marked.question().map(|answer| {
            let rule = marked.nameless();
            let text = marked.text().to_owned();
            self.rules.insert(text, Some(rule.clone()));
            Answer {
                rule,
                answer,
                logged: None,
            }
        }));
        contradiction
    }
}

/// The text of a rule about which the line with this index has an answer. An old log has only
/// the name there. `None` if the log does not say it.
fn text_in_old_log(
    model: &TargetModel,
    lines: &[Line],
    index: usize,
    name: &str,
) -> Option<String> {
    let find = |text: &str| {
        let rules = RuleSet::split(model, text).ok()?.into_iter();
        let mut texts = rules.filter(|(_, rule)| rule.name == name);
        texts.next().map(|(text, _)| text)
    };
    let (before, after) = lines.split_at(index);
    match &lines[index].event {
        // About all rules that the run had then.
        Event::Continued { .. } => {
            let rules = rules_after(model, before).ok()?.into_iter();
            let mut rules = rules.filter(|rule| rule.name == name);
            rules.next().map(|rule| rule.text)
        }
        Event::Answered { call, .. } => match &before.get(*call as usize)?.event {
            Event::Called { call, .. } => match call {
                Call::SubmitRule(arguments) => find(&arguments.rules),
                Call::Check(CheckArguments { rules, .. }) => find(rules.as_ref()?),
                _ => None,
            },
            _ => None,
        },
        Event::SearchChecked(checked) => {
            let is_search = |line: &&Line| matches!(line.event, Event::Searched(_));
            let search = before.iter().rfind(is_search)?.number;
            let changes = after.iter().filter_map(|line| match &line.event {
                Event::Changed(change) if change.call() == search => Some(change.added()),
                _ => None,
            });
            let left_out = checked.left_out.iter().map(|left_out| &left_out.rule);
            left_out
                .chain(changes.flatten())
                .find_map(|text| find(text))
        }
        _ => None,
    }
}

/// The last answer in the log that says that this rule of the run is proved. It is about this
/// rule, and not about another one that had the same name before.
pub fn last_proof(lines: &[Line], rule: &Logged) -> Option<Earlier> {
    let is_of_search = lines
        .get(rule.call as usize)
        .is_some_and(|line| matches!(line.event, Event::Searched(_)));
    let mut prover = None;
    let mut last = None;
    for Line { number, event, .. } in lines {
        let is_about = match event {
            Event::Started { prover: now, .. } => {
                prover.clone_from(now);
                false
            }
            Event::Continued { prover: now, .. } => {
                prover.clone_from(now);
                *number > rule.changed
            }
            Event::ProvedAgain(_) => *number > rule.changed,
            // The next search has another line, and the rules of this one have its number.
            Event::SearchChecked(_) => is_of_search && *number > rule.call,
            Event::Answered { call, .. } => *call == rule.call,
            _ => false,
        };
        let mut proofs = event.questions().into_iter().flat_map(|all| &all.proofs);
        if is_about && proofs.any(|proof| proof.rule == rule.name) {
            last = Some(Earlier {
                line: *number,
                prover: prover.clone(),
            });
        }
    }
    last
}
