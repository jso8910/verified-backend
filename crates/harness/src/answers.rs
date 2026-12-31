//! What the log of a run says about its rules already, to compare each new answer of the
//! prover with all earlier ones about the same rule (Q308 and Q355).
//!
//! The same rule can be in several calls, and can have several names. So [`Answers`] compares
//! the rules themselves. Every new answer to one of the two questions about a rule goes
//! through [`Answers::add_new`], or through [`Answers::against`] when a run continues.
use std::{cell::LazyCell, collections::BTreeMap};

use model::TargetModel;
use rules::{Rule, RuleSet, test::About};
use search::Versions;

use crate::{
    log::{Contradiction, Earlier, Event, Line, StackPointer, Verdict, word},
    proved::{Marked, NotProved, contradiction, nameless, rules_after},
    tools::{Call, CheckArguments},
};

/// An answer of the prover or of the random tester.
#[derive(Clone)]
pub enum Said {
    Rule(Verdict),
    StackPointer(StackPointer),
}

impl Said {
    /// Whether both cannot be right. Only answers to the same question are compared.
    fn contradicts(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Rule(one), Self::Rule(other)) => one != other,
            (Self::StackPointer(one), Self::StackPointer(other)) => one.contradicts(other),
            _ => false,
        }
    }

    fn word(&self) -> String {
        match self {
            Self::Rule(verdict) => word(verdict),
            Self::StackPointer(answer) => word(&answer.answer),
        }
    }
}

/// An answer that the log does not have yet.
pub struct New<'a> {
    rule: &'a Rule,
    text: &'a str,
    said: Said,
    /// The answer in words, perhaps with an example.
    words: String,
}

impl<'a> New<'a> {
    /// Whether the result may be in the stack pointer. `None` if nobody asked.
    pub fn stack_pointer(marked: &'a Marked) -> Option<Self> {
        let said = Said::StackPointer(marked.question()?);
        Some(Self {
            rule: marked.rule(),
            text: marked.text(),
            words: marked.stack_pointer().unwrap_or_else(|| said.word()),
            said,
        })
    }

    /// Whether the rule is right. `None` if nobody knows.
    pub fn rule<T>(rule: &'a Rule, text: &'a str, result: &Result<T, NotProved>) -> Option<Self> {
        let said = Said::Rule(Verdict::of(result)?);
        let words = result.as_ref().err().map(ToString::to_string);
        Some(Self {
            rule,
            text,
            words: words.unwrap_or_else(|| said.word()),
            said,
        })
    }
}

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
    said: Said,
    /// `None` until the log has it.
    logged: Option<Earlier>,
}

impl Answers {
    /// All answers in a log.
    pub fn read(model: &TargetModel, lines: &[Line]) -> Self {
        let mut answers = Self::default();
        for (index, line) in lines.iter().enumerate() {
            let texts = LazyCell::new(|| texts_in_old_log(model, lines, index));
            answers.add_with(model, line.number, &line.event, |name| {
                texts.get(name).cloned()
            });
        }
        answers
    }

    /// The answers in a new line of the log.
    pub fn add(&mut self, model: &TargetModel, number: u64, event: &Event) {
        self.add_with(model, number, event, |_| None);
    }

    /// `text_of` gives the text of a rule for its name, if the line does not have it.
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
        if let Event::Optimizes(start) = event {
            self.prover = Some(start.prover.clone());
        }
        let Some(questions) = event.questions() else {
            return;
        };
        let answers = questions.stack_pointer.iter().filter_map(|answer| {
            let text = answer.text.clone().or_else(|| text_of(&answer.rule))?;
            Some((text, Said::StackPointer(answer.clone())))
        });
        let proofs = questions.proofs.iter().filter_map(|proof| {
            let (text, verdict) = match &proof.text {
                Some(text) => (text.clone(), proof.answer?),
                None => {
                    let text = text_of(&proof.rule)?;
                    let verdict = verdict_in_old_log(event, &proof.rule, &text)?;
                    (text, verdict)
                }
            };
            Some((text, Said::Rule(verdict)))
        });
        for (text, said) in answers.chain(proofs) {
            let read = |text: &String| match &RuleSet::parse(model, text).ok()?.rules[..] {
                [rule] => Some(nameless(rule)),
                _ => None,
            };
            let rule = self.rules.entry(text).or_insert_with_key(read).clone();
            // Nobody can submit a rule again that this version cannot read.
            self.all.extend(rule.map(|rule| Answer {
                rule,
                said,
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
    pub fn against(&self, new: &New) -> Option<Contradiction> {
        let old = self.opposite(new)?;
        let (about, question) = match new.said {
            Said::Rule(_) => (About::Rule, "whether it is right"),
            Said::StackPointer(_) => (
                About::StackPointer,
                "whether its result may be in the stack pointer",
            ),
        };
        let both = format!(
            "{question}: `{}` before, and now `{}`",
            old.said.word(),
            new.words
        );
        let both = contradiction(about, &new.rule.name, new.text, &both);
        Some(match &old.logged {
            Some(logged) => both.against(logged.clone()),
            None => both,
        })
    }

    /// Where the log has an answer that cannot be right if this one is.
    pub fn line_against(&self, new: &New) -> Option<Earlier> {
        self.opposite(new)?.logged.clone()
    }

    fn opposite(&self, new: &New) -> Option<&Answer> {
        let rule = nameless(new.rule);
        let others = self.all.iter();
        let others = others.filter(|old| old.rule == rule && old.said.contradicts(&new.said));
        others.max_by_key(|old| old.logged.as_ref().map(|logged| logged.line))
    }

    /// The same as [`Self::against`] for an answer that the log does not have yet. Another
    /// call can get one about the same rule before that, so it is remembered at once.
    pub fn add_new(&mut self, new: &New) -> Option<Contradiction> {
        let contradiction = self.against(new);
        let rule = nameless(new.rule);
        self.rules.insert(new.text.into(), Some(rule.clone()));
        self.all.push(Answer {
            rule,
            said: new.said.clone(),
            logged: None,
        });
        contradiction
    }
}

/// The texts of the rules that the line with this index has answers about, by their names. An
/// old log has only the names there. A text is missing if the log does not say it.
fn texts_in_old_log(model: &TargetModel, lines: &[Line], index: usize) -> BTreeMap<String, String> {
    let (before, after) = lines.split_at(index);
    let texts: Vec<&str> = match &lines[index].event {
        // About all rules that the run had then.
        Event::Continued { .. } | Event::ProvedAgain(_) => {
            let rules = rules_after(model, before).unwrap_or_default();
            return rules
                .into_iter()
                .map(|rule| (rule.name, rule.text))
                .collect();
        }
        Event::Answered { call, .. } => {
            let called = before.get(*call as usize).map(|line| &line.event);
            match called {
                Some(Event::Called { call, .. }) => match call {
                    Call::SubmitRule(arguments) => vec![&*arguments.rules],
                    Call::Check(CheckArguments { rules, .. }) => {
                        rules.as_deref().into_iter().collect()
                    }
                    _ => vec![],
                },
                _ => vec![],
            }
        }
        Event::SearchChecked(checked) => {
            let is_search = |line: &&Line| matches!(line.event, Event::Searched(_));
            let search = before.iter().rfind(is_search).map(|line| line.number);
            let changes = after.iter().filter_map(|line| match &line.event {
                Event::Changed(change) if Some(change.call()) == search => Some(change.added()),
                _ => None,
            });
            let left_out = checked.left_out.iter().map(|left_out| &*left_out.rule);
            let changes = changes.flatten().map(|text| &**text);
            changes.chain(left_out).collect()
        }
        _ => vec![],
    };
    let mut all = BTreeMap::new();
    for text in texts {
        for (text, rule) in RuleSet::split(model, text).unwrap_or_default() {
            // Nobody asked about a second rule with the same name.
            all.entry(rule.name).or_insert(text);
        }
    }
    all
}

/// Whether the rule was right, from what else an old log has in this line.
fn verdict_in_old_log(event: &Event, name: &str, text: &str) -> Option<Verdict> {
    match event {
        // Otherwise, the log would not have this line.
        Event::Continued { .. } | Event::ProvedAgain(_) => Some(Verdict::Proved),
        // The reasons are only sentences.
        Event::SearchChecked(checked) => {
            let mut left_out = checked.left_out.iter();
            (!left_out.any(|left_out| left_out.rule == text)).then_some(Verdict::Proved)
        }
        Event::Answered {
            answer: Ok(answer), ..
        } => {
            let mut rules = answer.get("rules")?.as_array()?.iter();
            let rule = rules.find(|rule| rule.get("name").is_some_and(|other| other == name))?;
            match rule.get("is_proved")?.as_bool()? {
                true => Some(Verdict::Proved),
                false => rule.get("problem")?.get("wrong").map(|_| Verdict::Wrong),
            }
        }
        _ => None,
    }
}
