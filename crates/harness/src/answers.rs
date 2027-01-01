//! What the log of a run says about its rules already, to compare each new answer of the
//! prover with all earlier ones about the same rule (Q308 and Q355).
//!
//! The same rule can be in several calls, and can have several names. So [`Answers`] compares
//! the rules themselves. Every new answer to one of the two questions about a rule goes
//! through [`Answers::add_new`].
use std::{cell::LazyCell, collections::BTreeMap};

use model::TargetModel;
use rules::{Rule, RuleSet, test::About};
use search::Versions;

use crate::{
    log::{Contradiction, Earlier, Event, Line, SearchedAgain, StackPointer, Verdict, word},
    proved::{Logged, Marked, NotProved, contradiction, refusals_in, rules_after, rules_of_run},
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
    /// What gave it, if not this version.
    prover: Option<Versions>,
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
            prover: None,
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
            prover: None,
        })
    }
}

#[derive(Clone, Default)]
pub struct Answers {
    all: Vec<Answer>,
    /// What gives the answers from here on, see [`Event::Started`].
    prover: Option<Versions>,
    /// [`Rule::without_names`] of each text, because reading one can need the solver. `None` if
    /// it is not a rule any more.
    rules: BTreeMap<String, Option<Rule>>,
    /// What a later part of the run refuses, with its line. It only counts after the change with
    /// this number: without that, the run still has the old rule.
    refusal: Option<(u64, SearchedAgain)>,
}

#[derive(Clone)]
struct Answer {
    /// See [`Rule::without_names`]: answers about equal ones are compared.
    rule: Rule,
    text: String,
    said: Said,
    /// `None` until the log has it.
    logged: Option<Earlier>,
    /// The run with this log, if it is another one, see [`Answers::of_run`].
    run: Option<String>,
}

impl Answer {
    fn explain(&self, why: Contradiction) -> Contradiction {
        match &self.logged {
            Some(logged) => why.against(logged.clone(), self.run.as_deref()),
            None => why,
        }
    }
}

/// The rule in this text, see [`Rule::without_names`].
fn read_rule(model: &TargetModel, text: &str) -> Option<Rule> {
    match &RuleSet::parse(model, text).ok()?.rules[..] {
        [rule] => Some(rule.without_names()),
        _ => None,
    }
}

impl Answers {
    /// All answers in a log.
    pub fn read(model: &TargetModel, lines: &[Line]) -> Self {
        Self::default().read_another(model, lines)
    }

    /// The same for another log. What these answers know about the texts of rules saves time,
    /// because most logs of a run have the same rules. A text that was no rule is read again,
    /// because that can be a lack of time.
    pub fn read_another(&self, model: &TargetModel, lines: &[Line]) -> Self {
        let rules = self.rules.iter().filter(|(_, rule)| rule.is_some());
        let mut answers = Self {
            rules: rules
                .map(|(text, rule)| (text.clone(), rule.clone()))
                .collect(),
            ..Self::default()
        };
        for (index, line) in lines.iter().enumerate() {
            let texts = LazyCell::new(|| texts_in_old_log(model, lines, index));
            answers.add_with(model, line.number, &line.event, |name| {
                texts.get(name).cloned()
            });
        }
        answers
    }

    /// The answers in the log of this run about its rules, see [`rules_of_run`]. An
    /// optimization compares its own answers with them too, because it need not start with
    /// these rules, and they are still used (Q317).
    pub fn of_run(model: &TargetModel, run: &str, lines: &[Line]) -> Result<Self, String> {
        let rules = rules_of_run(model, lines)?;
        let answers = Self::read(model, lines).about(model, run, &rules)?;
        Ok(answers.with_refusals(model, run, lines))
    }

    /// Adds what later parts of this run have refused. The run does not have these rules any
    /// more, but a "proved" about one of them still contradicts the refusal.
    pub fn with_refusals(mut self, model: &TargetModel, run: &str, lines: &[Line]) -> Self {
        for (line, again) in refusals_in(lines) {
            self.add_refused(model, again, line, Some(run));
        }
        self
    }

    /// Only the answers about these rules, each as one of this run, see [`Self::of_run`].
    pub fn about(self, model: &TargetModel, run: &str, rules: &[Logged]) -> Result<Self, String> {
        let mut answers = self;
        let rules = rules.iter().map(|rule| {
            let known = answers.rule(&rule.text).cloned();
            let read = known.or_else(|| read_rule(model, &rule.text));
            read.ok_or_else(|| format!("cannot read this rule of the run {run}: {}", rule.text))
        });
        let rules = rules.collect::<Result<Vec<_>, _>>()?;
        answers.all.retain(|answer| rules.contains(&answer.rule));
        for answer in &mut answers.all {
            answer.run = Some(run.into());
        }
        Ok(answers)
    }

    /// The rule in this text, see [`Rule::without_names`], if an answer had the same text.
    pub fn rule(&self, text: &str) -> Option<&Rule> {
        self.rules.get(text)?.as_ref()
    }

    /// What gave each "proved" about the rule with this text, in the order of the log. `None`
    /// for one that does not say it.
    pub fn proved_by(&self, text: &str) -> impl Iterator<Item = Option<&Versions>> {
        let rule = self.rule(text);
        let is_it = move |answer: &&Answer| {
            Some(&answer.rule) == rule && matches!(answer.said, Said::Rule(Verdict::Proved))
        };
        let all = self.all.iter().filter(is_it);
        all.map(|answer| answer.logged.as_ref()?.prover.as_ref())
    }

    /// These answers of a run, without each "proved" that does not count any more in an
    /// optimization whose log has this (Q570), or in the run (Q623): one about this rule with any
    /// names (Q613), from before the refusal, and known to be from another version than the one
    /// that refused it. Everything else still counts, such as an answer about the stack pointer.
    /// Nobody may use this for the answers of an optimization.
    pub fn without_refused(&self, model: &TargetModel, again: &SearchedAgain) -> Self {
        let old = &again.old.text;
        let old = self.rule(old).cloned().or_else(|| read_rule(model, old));
        let mut answers = self.clone();
        answers.all.retain(|answer| {
            let is_proved = matches!(answer.said, Said::Rule(Verdict::Proved));
            let is_old = answer.logged.as_ref().is_some_and(|logged| {
                let prover = logged.prover.as_ref();
                let is_other = prover.is_some_and(|prover| *prover != again.prover);
                is_other && logged.line < again.lines_of_run
            });
            !(Some(&answer.rule) == old.as_ref() && is_proved && is_old)
        });
        answers
    }

    /// The start of an optimization or a later part of a run has refused this rule, and only
    /// this line says so. It counts like every other "wrong". `log` is the one with this line,
    /// if it is another one.
    pub fn add_refused(
        &mut self,
        model: &TargetModel,
        again: &SearchedAgain,
        line: u64,
        log: Option<&str>,
    ) {
        let verdict = Said::Rule(Verdict::Wrong);
        let logged = Earlier {
            line,
            prover: Some(again.prover.clone()),
        };
        self.add_logged(model, again.old.text.clone(), verdict, logged, log);
    }

    /// New answers are compared with these too.
    pub fn extend(&mut self, others: Self) {
        self.all.extend(others.all);
    }

    /// The answers in another log that contradict these ones.
    pub fn contradictions(&self, model: &TargetModel, log: &Self) -> Vec<Contradiction> {
        let found = log.all.iter().filter_map(|answer| {
            self.opposite(&answer.rule, &answer.said)?;
            let logged = answer.logged.as_ref()?;
            let named = RuleSet::parse(model, &answer.text).ok()?;
            let mut why = self.against(&New {
                rule: named.rules.first()?,
                text: &answer.text,
                said: answer.said.clone(),
                words: answer.said.word(),
                prover: logged.prover.clone(),
            })?;
            let line = logged.line + 1;
            why.reason += &format!(". The other answer is in line {line} of the log");
            if let Some(run) = &answer.run {
                why.reason += &format!(" of the run {run}");
            }
            Some(why)
        });
        found.collect()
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
        if let Event::BetterRules(better) = event {
            self.prover = Some(better.prover.clone());
            let again = better.searched_again.clone();
            self.refusal = again.map(|again| (number, again));
        }
        if let Event::Changed(change) = event
            && let Some((line, again)) = self.refusal.take_if(|(line, _)| *line == change.call())
        {
            *self = self.without_refused(model, &again);
            self.add_refused(model, &again, line, None);
        }
        if let Event::Optimizes(start) = event {
            self.prover = Some(start.prover.clone());
            if let Some(again) = &start.searched_again {
                self.add_refused(model, again, number, None);
            }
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
            let logged = Earlier {
                line: number,
                prover: self.prover.clone(),
            };
            self.add_logged(model, text, said, logged, None);
        }
    }

    fn add_logged(
        &mut self,
        model: &TargetModel,
        text: String,
        said: Said,
        logged: Earlier,
        run: Option<&str>,
    ) {
        let read = |text: &String| read_rule(model, text);
        let rule = self.rules.entry(text.clone()).or_insert_with_key(read);
        // Nobody can submit a rule again that this version cannot read.
        self.all.extend(rule.clone().map(|rule| Answer {
            rule,
            text,
            said,
            run: run.map(Into::into),
            logged: Some(logged),
        }));
    }

    /// The contradiction if any earlier answer about this rule says something else. One
    /// without an answer in time between the two changes nothing. It names the last such line
    /// of the log, if there is one.
    pub fn against(&self, new: &New) -> Option<Contradiction> {
        let old = self.opposite(&new.rule.without_names(), &new.said)?;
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
        let mut both = contradiction(about, &new.rule.name, new.text, &both);
        if new.prover.is_some() {
            both.prover.clone_from(&new.prover);
        }
        Some(old.explain(both))
    }

    /// Adds where a log has an answer that cannot be right if this one is.
    pub fn explain(&self, new: &New, why: Contradiction) -> Contradiction {
        match self.opposite(&new.rule.without_names(), &new.said) {
            Some(old) => old.explain(why),
            None => why,
        }
    }

    /// The last such answer about the same rule, if possible in the own log.
    fn opposite(&self, rule: &Rule, said: &Said) -> Option<&Answer> {
        let others = self.all.iter();
        let others = others.filter(|old| old.rule == *rule && old.said.contradicts(said));
        others.max_by_key(|old| {
            let line = old.logged.as_ref().map(|logged| logged.line);
            (line.is_some(), old.run.is_none(), line)
        })
    }

    /// The same as [`Self::against`] for an answer that the log does not have yet. Another
    /// call can get one about the same rule before that, so it is remembered at once.
    pub fn add_new(&mut self, new: &New) -> Option<Contradiction> {
        let contradiction = self.against(new);
        let rule = new.rule.without_names();
        self.rules.insert(new.text.into(), Some(rule.clone()));
        self.all.push(Answer {
            rule,
            text: new.text.into(),
            said: new.said.clone(),
            logged: None,
            run: None,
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

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::common::model;

    const ADD: &str = "select add\n  (add $a $b)\n  ADD rd=$dst ra=$a rb=$b";
    const SUB: &str = "select sub\n  (sub $a $b)\n  SUB rd=$dst ra=$a rb=$b";

    /// The prover has proved these rules.
    fn proved(rules: &[&str]) -> Event {
        let proofs = rules.iter().map(|text| {
            json!({
                "rule": "any", "text": text, "answer": "proved", "milliseconds": 1, "tested": "",
            })
        });
        let proofs: Vec<_> = proofs.collect();
        Event::ProvedAgain(serde_json::from_value(json!({ "proofs": proofs })).unwrap())
    }

    fn log(events: Vec<Event>) -> Vec<Line> {
        let lines = events.into_iter().enumerate().map(|(number, event)| Line {
            number: number as u64,
            milliseconds: 0,
            event,
        });
        lines.collect()
    }

    fn texts(answers: &Answers) -> Vec<&str> {
        answers.all.iter().map(|answer| &*answer.text).collect()
    }

    /// The time can be enough for the next log.
    #[test]
    fn a_text_that_was_no_rule_is_read_again() {
        let late = Answers {
            rules: [(ADD.to_owned(), None)].into(),
            ..Answers::default()
        };
        let other = late.read_another(model("toymin"), &log(vec![proved(&[ADD])]));
        assert_eq!(texts(&other), [ADD]);
        assert!(other.rule(ADD).is_some());
    }

    /// An optimization compares its answers only with those about rules that the run still has.
    #[test]
    fn only_answers_about_rules_of_the_run_count() {
        let change = json!({ "call": 0, "removed": [], "added": [ADD] });
        let change = Event::Changed(serde_json::from_value(change).unwrap());
        let lines = log(vec![change, proved(&[SUB, ADD])]);
        let model = model("toymin");
        assert_eq!(texts(&Answers::read(model, &lines)), [SUB, ADD]);
        let of_run = Answers::of_run(model, "run", &lines).unwrap();
        assert_eq!(texts(&of_run), [ADD]);
        assert_eq!(of_run.all[0].run.as_deref(), Some("run"));
    }

    /// Q606: the names of the values do not count either, in the log of one run and in two logs.
    #[test]
    fn answers_about_a_rule_with_other_names_are_compared() {
        let model = model("toymin");
        let long = "select long\n  (sub (sub $a $b) $c)\n  SUB rd=$t ra=$a rb=$b\n  \
                    SUB rd=$dst ra=$t rb=$c";
        let renamed = "select long\n  (sub (sub $t $c) $x)\n  SUB rd=$a ra=$t rb=$c\n  \
                       SUB rd=$dst ra=$a rb=$x";
        let swapped = long.replace("SUB rd=$t ra=$a rb=$b", "SUB rd=$t ra=$b rb=$a");
        for (first, other, is_same) in [
            (long, renamed, true),
            (long, &*swapped, false),
            (renamed, &*swapped, false),
            (
                "rewrite x\n  (sub $a (sub $b $c))\n  (add (sub $a $b) $c)",
                "rewrite y\n  (sub $c (sub $a $b))\n  (add (sub $c $a) $b)",
                true,
            ),
            (
                "combine x\n  (add (sub $a $b) $b)\n  $a",
                "combine x\n  (add (sub $b $a) $a)\n  $b",
                true,
            ),
            (
                "combine x\n  (add (sub $a $b) $b)\n  $a",
                "combine x\n  (add (sub $a $b) $b)\n  $b",
                false,
            ),
        ] {
            let change = || {
                let change = json!({ "call": 0, "removed": [], "added": [first] });
                Event::Changed(serde_json::from_value(change).unwrap())
            };
            let lines = log(vec![change(), proved(&[first])]);
            let of_run = Answers::of_run(model, "run", &lines).unwrap();
            let rule = &RuleSet::parse(model, other).unwrap().rules[0];
            let wrong = Err::<(), _>(NotProved::Wrong("an example".into()));
            let new = New::rule(rule, other, &wrong).unwrap();
            for known in [Answers::read(model, &lines), of_run] {
                assert_eq!(known.against(&new).is_some(), is_same, "{other}");
                assert_eq!(known.clone().add_new(&new).is_some(), is_same, "{other}");
            }
            // The run still has the rule of this answer.
            let lines = log(vec![change(), proved(&[other])]);
            let of_run = Answers::of_run(model, "run", &lines).unwrap();
            assert_eq!(texts(&of_run).len(), usize::from(is_same), "{other}");
        }
    }

    /// Q570 and Q613: only a "proved" of another version about the replaced rule, with any names.
    #[test]
    fn only_an_old_proof_of_the_replaced_rule_does_not_count() {
        let model = model("toymin");
        let wrong = "select add\n  (add $a $b)\n  SUB rd=$dst ra=$a rb=$b";
        let renamed = wrong.replace("select add\n", "select plus\n");
        let other_names = wrong.replace("$a", "$x");
        let swapped = wrong.replace("ra=$a rb=$b", "ra=$b rb=$a");
        let version = |tool: &str| json!({ "specification": "s", "tool": tool, "z3": "1" });
        let again: SearchedAgain = serde_json::from_value(json!({
            "optimization": "first", "old_name": "add", "old": { "text": wrong, "line": 0 },
            "reason": "an example", "old_prover": version("old"), "prover": version("now"),
            "lines_of_run": 1, "new_name": "new", "new": ADD,
        }))
        .unwrap();
        for (text, answer, tool, counts) in [
            (wrong, "proved", Some("old"), false),
            (wrong, "proved", Some("another"), false),
            (&*renamed, "proved", Some("old"), false),
            (&*other_names, "proved", Some("old"), false),
            (&*other_names, "proved", Some("now"), true),
            (&*other_names, "proved", None, true),
            (&*other_names, "wrong", Some("old"), true),
            (&*swapped, "proved", Some("old"), true),
            (wrong, "proved", Some("now"), true),
            (wrong, "proved", None, true),
            (wrong, "wrong", Some("old"), true),
            (SUB, "proved", Some("old"), true),
            (ADD, "proved", Some("old"), true),
            (wrong, "stack pointer", Some("old"), true),
        ] {
            let mut event = json!({
                "proof_seconds": 1.0, "question_seconds": 1.0, "proofs": [], "stack_pointer": [],
                "prover": tool.map(version),
            });
            match answer {
                "stack pointer" => {
                    event["stack_pointer"] = json!([{
                        "rule": "add", "text": text, "answer": "no", "solver": {},
                    }]);
                }
                _ => {
                    event["proofs"] = json!([{
                        "rule": "add", "text": text, "answer": answer, "milliseconds": 1,
                        "tested": "",
                    }]);
                }
            }
            let event = serde_json::from_value(json!({ "continued": event })).unwrap();
            let answers = Answers::read(model, &log(vec![event]));
            assert_eq!(texts(&answers), [text]);
            let left = answers.without_refused(model, &again);
            assert_eq!(
                left.all.len(),
                usize::from(counts),
                "{text} {answer} {tool:?}"
            );
            // The log got this answer after the refusal.
            let later = SearchedAgain {
                lines_of_run: 0,
                ..again.clone()
            };
            assert_eq!(answers.without_refused(model, &later).all.len(), 1);
        }
    }

    /// Q623: the refusal of a later part of the run counts instead of the old "proved", but only
    /// with the change. Without it, the run still has the old rule.
    #[test]
    fn a_later_part_refuses_a_rule_with_its_change() {
        let model = model("toymin");
        let wrong = "select add\n  (add $a $b)\n  SUB rd=$dst ra=$a rb=$b";
        let version = |tool: &str| json!({ "specification": "s", "tool": tool, "z3": "1" });
        let event = |event| serde_json::from_value::<Event>(event).unwrap();
        let old = event(json!({ "continued": {
            "proof_seconds": 1.0, "question_seconds": 1.0, "prover": version("old"),
            "stack_pointer": [], "proofs": [{
                "rule": "add", "text": wrong, "answer": "proved", "milliseconds": 1, "tested": "",
            }],
        } }));
        let added = event(json!({ "changed": { "call": 0, "removed": [], "added": [wrong] } }));
        let better = event(json!({ "better_rules": {
            "part": "again", "search": "found", "search_log": "", "proof_seconds": 1.0,
            "question_seconds": 1.0, "prover": version("now"), "replaced": [], "never_used": [],
            "stack_pointer": [], "proofs": [], "searched_again": {
                "optimization": "again", "old_name": "add", "old": { "text": wrong, "line": 0 },
                "reason": "an example", "old_prover": version("old"), "prover": version("now"),
                "lines_of_run": 2, "new_name": "new", "new": ADD,
            },
        } }));
        let change = event(json!({ "changed": {
            "call": 2, "removed": ["add"], "added": [ADD], "places": ["add"],
        } }));
        let all = log(vec![old, added, better, change]);
        for (lines, expected) in [
            (&all[..3], Said::Rule(Verdict::Proved)),
            (&all[..], Said::Rule(Verdict::Wrong)),
        ] {
            let of_run = Answers::of_run(model, "run", lines).unwrap();
            for answers in [Answers::read(model, lines), of_run] {
                let said: Vec<_> = answers.all.iter().map(|one| one.said.word()).collect();
                assert_eq!(said, [expected.word()]);
            }
        }
    }
}
