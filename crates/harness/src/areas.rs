//! Areas: which agent of the optimization harness may change a rule.
//!
//! They only keep agents out of each other's way. Whether a rule is correct is never
//! decided here, and an allowed one still needs its proof. [`crate::Optimization`] uses it.
//!
//! For each submission, the caller
//! 1. calls [`Areas::check`] right after the format,
//! 2. calls [`Areas::complete`] when it knows the costs, and asks the orchestrator about each
//!    open part of a [`Decision::Ask`]. After each [`Areas::decide`], it starts again with 1,
//!    because one answer can settle several parts.
//! 3. calls [`Areas::record`] once, when the areas refused the submission or when its rules
//!    are accepted. After an error, it starts again with 1.
//!
//! The decisions are in "Areas of the optimization harness" in docs/decisions.md.
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::{self, Display, Formatter},
};

use model::TargetModel;
use rules::{Node, Rule, outline::Outline};
use serde::{Deserialize, Serialize};

/// How many operations an entry can have inside each other.
const MAX_DEPTH: usize = 2;

/// As the orchestrator writes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Area {
    pub name: String,
    pub description: String,
    /// The text of an [`Outline`] each. An agent that looks for larger patterns can have none.
    pub entries: Vec<String>,
}

/// Everything except the lists as outlines, which need the model. So the log can have it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    is_on: bool,
    areas: Vec<Area>,
    /// What the orchestrator said, for each area, idea and [`question`]. An answer holds only
    /// for the area that it was about (Q531).
    decided: BTreeMap<String, BTreeMap<String, BTreeMap<String, Answers>>>,
    /// The agent that wrote a rule of this round, by its name, if it fitted no list.
    authors: BTreeMap<String, String>,
    /// The ideas with an appeal.
    appeals: BTreeSet<String>,
    counts: Counts,
}

/// What the orchestrator said about one [`question`] of an idea.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Answers {
    /// About a new rule, or about replacing an old one.
    rule: Answer,
    /// About removing an old rule, which is a question of its own (Q434). A yes also allows
    /// replacing it. A no does not forbid that (Q516).
    removing: Answer,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Answer {
    /// The texts of the note for which it said yes. A changed note is another idea (Q424).
    allowed: BTreeSet<String>,
    /// For every text of the note.
    is_denied: bool,
}

impl Answer {
    /// The last answer counts, so a no ends every earlier yes (Q510).
    fn add(&mut self, note: &str, is_allowed: bool) {
        match is_allowed {
            true => {
                self.allowed.insert(note.into());
            }
            false => {
                self.allowed.clear();
                self.is_denied = true;
            }
        }
    }
}

/// What the areas cost, for the report of a run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    /// Submissions.
    pub refused: u64,
    /// Decisions of the orchestrator about an idea.
    pub allowed: u64,
    pub denied: u64,
    pub appeals: u64,
    /// Accepted rules that were in scope only because another one needed them.
    pub needed: u64,
    /// Those of `needed` whose idea the orchestrator had refused (Q344).
    pub needed_but_denied: u64,
}

#[derive(Clone)]
pub struct Areas {
    state: State,
    /// The entries of each area, in the same order.
    lists: Vec<Vec<Outline>>,
}

/// One part of a submission.
///
/// The authors are stored by the names of their rules, and nothing here knows the accepted
/// rules. So the caller must make sure that an old rule is the accepted one with its name,
/// and that no new one has the name of another accepted rule.
#[derive(Clone, Copy, Debug)]
pub enum Edit<'a> {
    Add(&'a Rule),
    /// Both can have the same name.
    Replace {
        old: &'a Rule,
        new: &'a Rule,
    },
    Remove(&'a Rule),
}

/// Which rule of an [`Edit`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Part {
    /// The one that is replaced or removed.
    Old,
    New,
}

impl<'a> Edit<'a> {
    pub fn rule(self, part: Part) -> Option<&'a Rule> {
        match (self, part) {
            (Self::Replace { old, .. } | Self::Remove(old), Part::Old) => Some(old),
            (Self::Add(new) | Self::Replace { new, .. }, Part::New) => Some(new),
            (Self::Add(_), Part::Old) | (Self::Remove(_), Part::New) => None,
        }
    }

    /// Whether this part is an old rule, and nothing is left of what it was for. So a new rule
    /// with another outermost operation does not count as a new version of it (Q509).
    pub fn removes(self, part: Part) -> bool {
        match (self, part) {
            (Self::Add(_), _) | (_, Part::New) => false,
            (Self::Replace { old, new }, Part::Old) => outermost(old) != outermost(new),
            (Self::Remove(_), Part::Old) => true,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Submission<'a> {
    pub agent: &'a str,
    /// The name of the agent's area. Several agents can have the same one.
    pub area: &'a str,
    /// Names one idea in the whole run, so two agents must not use the same text.
    pub idea: &'a str,
    /// The text of the note that explains the idea, as it was when this was submitted.
    pub note: &'a str,
    pub edits: &'a [Edit<'a>],
}

/// With the reason, which is only for the log. The agent gets [`Decision::heard`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Decision {
    InScope(Allowed),
    Refused(Refused),
    /// The orchestrator decides about each of these rules of the edit.
    Ask(Vec<Part>),
    /// In scope if a rule in scope needs it. Otherwise refused, or a question for the
    /// orchestrator.
    IfNeeded(Option<Refused>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Allowed {
    AreasAreOff,
    List,
    Orchestrator,
    /// It fits no list, and the agent wrote it in this round.
    Author,
    Needed,
    /// The orchestrator refused its idea, but a rule in scope needs it (Q344).
    NeededButDenied,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Refused {
    /// It fits the list of this area.
    OtherArea(String),
    Orchestrator,
}

/// All that an agent hears about a submitted rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    InScope,
    Outside,
}

impl Display for Heard {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        f.write_str(match self {
            Self::InScope => "in scope",
            Self::Outside => "outside of your area",
        })
    }
}

/// Whose list a pattern fits, without a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    Yours,
    Another,
    Nobody,
}

impl Decision {
    /// None while nobody has decided.
    pub fn heard(&self) -> Option<Heard> {
        match self {
            Self::InScope(_) => Some(Heard::InScope),
            Self::Refused(_) => Some(Heard::Outside),
            Self::Ask(_) | Self::IfNeeded(_) => None,
        }
    }
}

/// The outermost operation of the left side. A comparison and its swapped one are the same.
fn outermost(rule: &Rule) -> Option<&'static str> {
    match &rule.pattern {
        Node::Operation(operation, _) => Some(operation.name().min(operation.swapped().name())),
        _ => None,
    }
}

/// What the orchestrator's answer about a rule holds for, besides the idea: new rules with the
/// same outermost operation, or only this old rule (Q350). It has the whole text of the old one,
/// because the author can replace it by one with the same name while the orchestrator thinks.
/// No operation has a space in its name.
pub fn question(model: &TargetModel, part: Part, rule: &Rule) -> Option<String> {
    match part {
        Part::Old => Some(format!("old {}", rule.text(model))),
        Part::New => outermost(rule).map(String::from),
    }
}

/// Whether [`Areas::complete`] can make `decision` out of `checked`, a result of
/// [`Areas::check`].
fn can_follow(checked: &Decision, decision: &Decision) -> bool {
    match (checked, decision) {
        (Decision::IfNeeded(Some(why)), Decision::Refused(refused)) => why == refused,
        (Decision::IfNeeded(None), Decision::Ask(_)) => true,
        (Decision::IfNeeded(why), Decision::InScope(allowed)) => *allowed == if_needed(why),
        _ => checked == decision,
    }
}

/// For a rule that is [`Decision::IfNeeded`], once a rule in scope needs it.
fn if_needed(refused: &Option<Refused>) -> Allowed {
    match refused {
        Some(Refused::Orchestrator) => Allowed::NeededButDenied,
        Some(Refused::OtherArea(_)) | None => Allowed::Needed,
    }
}

impl Answers {
    /// `None` if the orchestrator must be asked.
    fn about(&self, note: &str, (edit, part): (Edit, Part)) -> Option<bool> {
        let removes = edit.removes(part);
        let is_denied = self.rule.is_denied || removes && self.removing.is_denied;
        let is_allowed =
            self.removing.allowed.contains(note) || !removes && self.rule.allowed.contains(note);
        match (is_denied, is_allowed) {
            (true, _) => Some(false),
            (false, true) => Some(true),
            (false, false) => None,
        }
    }

    fn add(&mut self, note: &str, (edit, part): (Edit, Part), is_allowed: bool) {
        match edit.removes(part) {
            true => self.removing.add(note, is_allowed),
            false => {
                self.rule.add(note, is_allowed);
                // What nobody may replace, nobody may remove.
                if !is_allowed {
                    self.removing.add(note, false);
                }
            }
        }
    }
}

impl Areas {
    /// If they are off, everything is in scope, and the caller needs no other code.
    pub fn new(model: &TargetModel, is_on: bool, areas: Vec<Area>) -> Result<Self, String> {
        Self::continued(
            model,
            State {
                is_on,
                areas,
                decided: BTreeMap::new(),
                authors: BTreeMap::new(),
                appeals: BTreeSet::new(),
                counts: Counts::default(),
            },
        )
    }

    pub fn continued(model: &TargetModel, state: State) -> Result<Self, String> {
        let lists = lists(model, &state.areas)?;
        Ok(Self { state, lists })
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    /// `None` if they are off.
    pub fn areas(&self) -> Option<&[Area]> {
        self.state.is_on.then_some(&self.state.areas)
    }

    pub fn counts(&self) -> Counts {
        self.state.counts
    }

    /// The orchestrator changes the areas. After an error, the old ones stay.
    pub fn change(&mut self, model: &TargetModel, areas: Vec<Area>) -> Result<(), String> {
        self.lists = lists(model, &areas)?;
        self.state.areas = areas;
        Ok(())
    }

    /// The area with the most specific entry that fits. The lists are checked, so there is
    /// at most one.
    pub fn area_of(&self, left_side: &Node) -> Option<&Area> {
        let entries = self.state.areas.iter().zip(&self.lists);
        let entries = entries.flat_map(|(area, list)| list.iter().map(move |entry| (area, entry)));
        let fitting = entries.filter(|(_, entry)| entry.fits(left_side));
        let best = fitting.reduce(|best, other| match best.1.fits(other.1.left_side()) {
            true => other,
            false => best,
        });
        best.map(|(area, _)| area)
    }

    /// The entries of all areas as they are now. Every agent may see them, so nothing says
    /// which ones belong together, not even their order.
    pub fn entries(&self, model: &TargetModel) -> BTreeSet<String> {
        let lists = self.lists.iter().filter(|_| self.state.is_on);
        lists.flatten().map(|entry| entry.text(model)).collect()
    }

    /// For a pattern that an agent asks about: a left side, or that of an [`Outline`]. Parts
    /// of a general pattern can belong to other areas.
    pub fn owner(&self, area: &str, left_side: &Node) -> Owner {
        match self.area_of(left_side) {
            _ if !self.state.is_on => Owner::Yours,
            None => Owner::Nobody,
            Some(found) if found.name == area => Owner::Yours,
            Some(_) => Owner::Another,
        }
    }

    /// One decision for each edit, without costs.
    pub fn check(&self, model: &TargetModel, submission: &Submission) -> Vec<Decision> {
        let edits = submission.edits.iter();
        edits
            .map(|edit| self.check_edit(model, submission, *edit))
            .collect()
    }

    fn check_edit(&self, model: &TargetModel, submission: &Submission, edit: Edit) -> Decision {
        let check = |part, rule| self.check_rule(model, submission, edit, part, rule);
        match edit {
            Edit::Remove(old) => check(Part::Old, old),
            // Only an added rule can be in scope because another one needs it.
            Edit::Add(new) => match check(Part::New, new) {
                Decision::Refused(why) => Decision::IfNeeded(Some(why)),
                Decision::Ask(_) => Decision::IfNeeded(None),
                decision => decision,
            },
            Edit::Replace { old, new } => match (check(Part::Old, old), check(Part::New, new)) {
                (Decision::Refused(why), _) | (_, Decision::Refused(why)) => Decision::Refused(why),
                (Decision::Ask(old), Decision::Ask(new)) => Decision::Ask([old, new].concat()),
                (Decision::Ask(open), _) | (_, Decision::Ask(open)) => Decision::Ask(open),
                (_, of_new) => of_new,
            },
        }
    }

    /// The lists come first, so a change of them always counts.
    fn check_rule(
        &self,
        model: &TargetModel,
        submission: &Submission,
        edit: Edit,
        part: Part,
        rule: &Rule,
    ) -> Decision {
        if !self.state.is_on {
            return Decision::InScope(Allowed::AreasAreOff);
        }
        if let Some(area) = self.area_of(&rule.pattern) {
            return match area.name == submission.area {
                true => Decision::InScope(Allowed::List),
                false => Decision::Refused(Refused::OtherArea(area.name.clone())),
            };
        }
        let decided = self.state.decided.get(submission.area);
        let decided = decided.and_then(|ideas| ideas.get(submission.idea));
        let decided = question(model, part, rule).and_then(|question| decided?.get(&question));
        let decided = decided.and_then(|answers| answers.about(submission.note, (edit, part)));
        match (self.is_by_author(submission.agent, edit, part), decided) {
            // Also if the orchestrator refused the idea (Q351).
            (true, _) => Decision::InScope(Allowed::Author),
            (false, Some(true)) => Decision::InScope(Allowed::Orchestrator),
            (false, Some(false)) => Decision::Refused(Refused::Orchestrator),
            // Also if another agent wrote the rule in this round (Q341).
            (false, None) => Decision::Ask(vec![part]),
        }
    }

    /// The names of the rules that the orchestrator itself has refused, also if the list of
    /// another area refuses the same edit. There is no appeal against that (Q449).
    pub fn denied(&self, model: &TargetModel, submission: &Submission) -> BTreeSet<String> {
        let parts = submission.edits.iter().flat_map(|edit| {
            let rules = [Part::Old, Part::New].map(|part| Some((*edit, part, edit.rule(part)?)));
            rules.into_iter().flatten()
        });
        let denied = parts.filter(|(edit, part, rule)| {
            let decision = self.check_rule(model, submission, *edit, *part, rule);
            decision == Decision::Refused(Refused::Orchestrator)
        });
        denied.map(|(_, _, rule)| rule.name.clone()).collect()
    }

    /// Whether the agent wrote the old rule, and may do this without a question (Q342).
    fn is_by_author(&self, agent: &str, edit: Edit, part: Part) -> bool {
        let Some(old) = edit.rule(Part::Old) else {
            return false;
        };
        let author = self.state.authors.get(&old.name);
        author.is_some_and(|author| author == agent)
            && self.area_of(&old.pattern).is_none()
            && match edit.rule(part) {
                Some(rule) => outermost(rule) == outermost(old),
                None => false,
            }
    }

    /// Decides about each [`Decision::IfNeeded`] of [`Self::check`]. `is_worthwhile` says
    /// whether a rule of the submission is worthwhile together with these new rules of it.
    ///
    /// A rule stays `IfNeeded` only if one needs it that the orchestrator has not decided
    /// about. Then there is always a [`Decision::Ask`] too.
    pub fn complete<E>(
        &self,
        submission: &Submission,
        mut decisions: Vec<Decision>,
        mut is_worthwhile: impl FnMut(&Rule, &[&Rule]) -> Result<bool, E>,
    ) -> Result<Vec<Decision>, E> {
        let new: Vec<_> = submission
            .edits
            .iter()
            .map(|edit| edit.rule(Part::New))
            .collect();
        let all: Vec<_> = new.iter().copied().flatten().collect();
        let mut needs = |other: usize, rule: usize| {
            let (Some(other), Some(rule)) = (new[other], new[rule]) else {
                return Ok(false);
            };
            let is_other = |other: &&Rule| !std::ptr::eq(*other, rule);
            let without: Vec<_> = all.iter().copied().filter(is_other).collect();
            Ok(!std::ptr::eq(other, rule)
                && is_worthwhile(other, &all)?
                && !is_worthwhile(other, &without)?)
        };
        let mut is_needed = |rule: usize, by: &[usize]| {
            by.iter().try_fold(false, |found, other| {
                Ok::<_, E>(found || needs(*other, rule)?)
            })
        };
        let having = |decisions: &[Decision], is_it: fn(&Decision) -> bool| {
            let found = (0..decisions.len()).filter(|index| is_it(&decisions[*index]));
            found.collect::<Vec<_>>()
        };

        let in_scope = having(&decisions, |d| matches!(d, Decision::InScope(_)));
        for rule in having(&decisions, |d| matches!(d, Decision::IfNeeded(_))) {
            if is_needed(rule, &in_scope)?
                && let Decision::IfNeeded(why) = &decisions[rule]
            {
                decisions[rule] = Decision::InScope(if_needed(why));
            }
        }
        // The orchestrator can still allow these. If one of them needs another one, only the
        // first is a question. A rule never waits for one that waits already, so rules that
        // need each other do not all wait.
        let open = having(&decisions, |d| {
            matches!(d, Decision::Ask(_) | Decision::IfNeeded(None))
        });
        let mut asked = open.clone();
        for rule in having(&decisions, |d| *d == Decision::IfNeeded(None)) {
            if is_needed(rule, &asked)? {
                asked.retain(|other| *other != rule);
            } else {
                decisions[rule] = Decision::Ask(vec![Part::New]);
            }
        }
        for rule in having(&decisions, |d| matches!(d, Decision::IfNeeded(Some(_)))) {
            if !is_needed(rule, &open)?
                && let Decision::IfNeeded(Some(why)) = decisions[rule].clone()
            {
                decisions[rule] = Decision::Refused(why);
            }
        }
        Ok(decisions)
    }

    /// The orchestrator's answer about a part of a [`Decision::Ask`] in this edit. It holds only
    /// in this area (Q531). For a new rule, it holds for all versions with the same outermost operation until the end of
    /// the round. For an old one, only for that version of it, until it changes. A yes only
    /// holds for this text of the note, and one to replacing an old rule does not allow
    /// removing it. A no holds for every text, and ends an earlier yes. One to removing an old
    /// rule leaves open whether it can be replaced (Q516). False if there is an answer already, or no such rule.
    pub fn decide(
        &mut self,
        model: &TargetModel,
        (area, idea, note): (&str, &str, &str),
        (edit, part): (Edit, Part),
        is_allowed: bool,
    ) -> bool {
        let question = edit.rule(part).and_then(|rule| question(model, part, rule));
        let Some(question) = question else {
            return false;
        };
        let decided = self.state.decided.entry(area.into()).or_default();
        let decided = decided.entry(idea.into()).or_default();
        let answers = decided.entry(question).or_default();
        if answers.about(note, (edit, part)).is_some() {
            return false;
        }
        answers.add(note, (edit, part), is_allowed);
        match is_allowed {
            true => self.state.counts.allowed += 1,
            false => self.state.counts.denied += 1,
        }
        true
    }

    /// Whether the agent can ask the orchestrator to look at a refusal, which it can once for
    /// each idea. If the orchestrator agrees, it [changes](Self::change) the lists.
    pub fn appeal(&mut self, idea: &str) -> bool {
        let is_first = self.state.appeals.insert(idea.into());
        self.state.counts.appeals += u64::from(is_first);
        is_first
    }

    pub fn has_appeal(&self, idea: &str) -> bool {
        self.state.appeals.contains(idea)
    }

    /// Once for each submission: when the areas refused it, or when its rules are accepted.
    /// Not if it fails for another reason.
    ///
    /// An error if something is undecided, or if the areas, answers or authors changed since
    /// [`Self::check`], for example during a long proof. Then nothing is recorded. So the
    /// caller must accept the rules only after this, and let nothing change in between. It
    /// must also start again if the costs changed, or if an old rule is no longer the accepted
    /// one with its name, because neither is looked at here.
    pub fn record(
        &mut self,
        model: &TargetModel,
        submission: &Submission,
        decisions: &[Decision],
    ) -> Result<(), String> {
        if decisions.len() != submission.edits.len() {
            return Err("each part of a submission needs a decision".into());
        }
        if !self.state.is_on {
            return Ok(());
        }
        let checked = self.check(model, submission);
        let mut both = checked.iter().zip(decisions);
        if !both.all(|(checked, decision)| can_follow(checked, decision)) {
            return Err("the areas have changed, so check the submission again".into());
        }
        let is_refused = |decision: &Decision| matches!(decision, Decision::Refused(_));
        if decisions.iter().any(is_refused) {
            self.state.counts.refused += 1;
            return Ok(());
        }
        if decisions.iter().any(|decision| decision.heard().is_none()) {
            return Err("nobody has decided about a rule yet".into());
        }
        let count = |allowed| {
            let is_it = |decision: &&Decision| **decision == Decision::InScope(allowed);
            decisions.iter().filter(is_it).count() as u64
        };
        let denied = count(Allowed::NeededButDenied);
        self.state.counts.needed += count(Allowed::Needed) + denied;
        self.state.counts.needed_but_denied += denied;
        let rules = |part| {
            submission
                .edits
                .iter()
                .filter_map(move |edit| edit.rule(part))
        };
        for old in rules(Part::Old) {
            self.state.authors.remove(&old.name);
            // The new version can have the same name, and is another rule.
            if let Some(question) = question(model, Part::Old, old) {
                let areas = self.state.decided.values_mut();
                for decided in areas.flat_map(BTreeMap::values_mut) {
                    decided.remove(&question);
                }
            }
        }
        for new in rules(Part::New) {
            if self.area_of(&new.pattern).is_none() {
                let agent = submission.agent.into();
                self.state.authors.insert(new.name.clone(), agent);
            }
        }
        Ok(())
    }

    /// `new` continues the work of `old`, for example after a crash.
    pub fn take_over(&mut self, old: &str, new: &str) {
        let authors = self.state.authors.values_mut();
        for author in authors.filter(|author| *author == old) {
            *author = new.into();
        }
    }

    /// From now on, the orchestrator decides again about each rule that fits no list.
    pub fn end_round(&mut self) {
        self.state.decided.clear();
        self.state.authors.clear();
    }
}

/// Reads the entries of each area, and makes sure that no left side belongs to two areas.
///
/// Why this is enough: if two entries of different areas fit a left side and neither is more
/// specific, one of their common parts fits it too. That is an entry, and more specific than
/// both. So the most specific entries that fit are all in one area.
fn lists(model: &TargetModel, areas: &[Area]) -> Result<Vec<Vec<Outline>>, String> {
    let mut names = BTreeSet::new();
    if let Some(twice) = areas.iter().find(|area| !names.insert(&area.name)) {
        return Err(format!("two areas are named `{}`", twice.name));
    }
    let read = |area: &Area, text: &String| {
        let explain = |error| format!("area `{}`, entry `{text}`: {error}", area.name);
        let entry = Outline::parse(model, text).map_err(explain)?;
        match entry.depth() {
            0..=MAX_DEPTH => Ok(entry),
            depth => Err(explain(format!(
                "it is {depth} operations deep, and at most {MAX_DEPTH} are allowed"
            ))),
        }
    };
    let read_all = |area: &Area| area.entries.iter().map(|text| read(area, text)).collect();
    let lists: Vec<Vec<_>> = areas.iter().map(read_all).collect::<Result<_, String>>()?;

    let covers = |a: &Outline, b: &Outline| a.fits(b.left_side());
    let is_entry = |part: &Outline| {
        let mut entries = lists.iter().flatten();
        entries.any(|entry| covers(entry, part) && covers(part, entry))
    };
    for (index, list) in lists.iter().enumerate() {
        for (other_index, other_list) in lists.iter().enumerate().skip(index + 1) {
            for (a, b) in list
                .iter()
                .flat_map(|a| other_list.iter().map(move |b| (a, b)))
            {
                let both = || {
                    let [first, second] = [index, other_index].map(|index| &areas[index].name);
                    let (a, b) = (a.text(model), b.text(model));
                    format!("`{a}` of the area `{first}` and `{b}` of the area `{second}`")
                };
                match (covers(a, b), covers(b, a)) {
                    (true, true) => {
                        return Err(format!("{} are the same. Remove one of them", both()));
                    }
                    (false, false) => {}
                    _ => continue,
                }
                if let Some(missing) = a.common(b).iter().find(|part| !is_entry(part)) {
                    return Err(format!(
                        "{} overlap, and neither is more specific. Add the entry `{}`, which fits \
                         both, to the area that it should belong to",
                        both(),
                        missing.text(model)
                    ));
                }
            }
        }
    }
    Ok(lists)
}
