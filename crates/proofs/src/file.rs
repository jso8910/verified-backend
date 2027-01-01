//! The file with the proofs. Only this code writes it, so it reads nothing that it
//! would have written in another way.
use std::{
    collections::BTreeSet,
    fmt::{self, Display, Formatter},
    io,
    path::Path,
};

use prover::{Decision, Method};
use rules::stack_pointer::StackPointer;
use source_hash::files::replace;

use crate::{Steps, Versions};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProofFile {
    pub versions: Versions,
    /// One for each rule, in the order of the rule file.
    pub entries: Vec<Entry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The name of the rule.
    pub name: String,
    /// See [`crate::rule_hash`].
    pub hash: String,
    pub answer: Answer,
    /// Below the line of a rule that is proved with them. If the answer is another one now,
    /// they stay, so that `vb prove` can try them again. The hash covers them.
    pub steps: Option<Steps>,
    /// Two answers about the rule contradict each other, now or earlier. It stays until the
    /// rule or something in the first line changes, and `vb prove` fails until then. For a rule
    /// of a run, it stays until the rule changes, see [`Entry::stays_contradicted`]. The
    /// answer is then the one that refuses more, see [`Answer::can_be_contradicted`].
    pub contradicted: bool,
    pub origin: Origin,
}

impl Entry {
    /// Whether the contradiction stays although something in the first line has changed (Q356).
    /// The run has ended for good, so no new answer may make its rule usable again. The stored
    /// answer stays for the same reason.
    pub(crate) fn stays_contradicted(&self) -> bool {
        self.contradicted && self.origin.run().is_some()
    }

    /// Whether a proof has steps exactly if the line says so. Without a proof, only the hash
    /// can say whether some are missing.
    pub(crate) fn check_steps(&self) -> Result<(), String> {
        let name = &self.name;
        match (self.answer, &self.steps) {
            (
                Answer::Proved {
                    way: Way::InSteps, ..
                },
                None,
            ) => Err(format!("{name}: the steps of its proof are missing")),
            (
                Answer::Proved {
                    way: Way::Alone(_), ..
                },
                Some(_),
            ) => Err(format!(
                "{name}: it has steps, but its line does not say so"
            )),
            _ => Ok(()),
        }
    }
}

/// How a rule is proved. The file has one word for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Alone(Method),
    /// With [`Entry::steps`]. The methods of the facts are there.
    InSteps,
}

const IN_STEPS: &str = "steps";

impl Way {
    fn word(self) -> &'static str {
        match self {
            Self::Alone(method) => word(&Method::WORDS, method),
            Self::InSteps => IN_STEPS,
        }
    }

    fn named(word: &str) -> Option<Self> {
        match word {
            IN_STEPS => Some(Self::InSteps),
            _ => named(&Method::WORDS, word).map(Self::Alone),
        }
    }
}

/// The answer of the prover. Only the first one lets a rule be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Proved {
        way: Way,
        /// `None` if nobody has to ask, see `rules::stack_pointer::is_open`.
        stack_pointer: Option<StackPointer>,
    },
    Wrong,
    Unknown,
    Unsupported,
    /// The rule can never apply, or something failed. If random inputs and the solver
    /// contradict each other, the answer is [`Self::Wrong`].
    Error,
    /// There is no proof any more, but an earlier one had the answer `not-sp`, which stays.
    /// Otherwise "no", then no answer in time, then "yes" would hide a contradiction.
    UnknownNotSp,
    /// The same after [`Self::Unsupported`].
    UnsupportedNotSp,
    /// The same after [`Self::Error`].
    ErrorNotSp,
}

/// The answers without a proof that do not say that the rule is wrong, and what they are if
/// `not-sp` stays.
const MISSING: [(Answer, Answer); 3] = [
    (Answer::Unknown, Answer::UnknownNotSp),
    (Answer::Unsupported, Answer::UnsupportedNotSp),
    (Answer::Error, Answer::ErrorNotSp),
];

/// Where a rule comes from. The name is `RUN` for a run, and `RUN/NAME` for one of its
/// optimizations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    HandWritten,
    /// The search of this run, or at the start of this optimization.
    Search(String),
    /// An LLM agent of this run or optimization.
    Llm(String),
}

/// The word of the file.
impl Display for Origin {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        match self {
            Self::HandWritten => write!(f, "hand-written"),
            Self::Search(run) => write!(f, "search:{run}"),
            Self::Llm(run) => write!(f, "llm:{run}"),
        }
    }
}

impl Origin {
    /// The run, also for a rule of one of its optimizations.
    fn run(&self) -> Option<&str> {
        match self {
            Self::HandWritten => None,
            Self::Search(name) | Self::Llm(name) => Some(match name.split_once('/') {
                Some((run, _)) => run,
                None => name,
            }),
        }
    }

    /// The rules of a file come from one run at most: a run uses only its own rules. Those of
    /// several optimizations of this run may be together, because one can start with the rules
    /// of another (Q574). The error names all runs. Hand-written rules may be beside those of a
    /// run.
    pub(crate) fn check_one_run<'o>(
        origins: impl IntoIterator<Item = &'o Self>,
    ) -> Result<(), String> {
        let runs: BTreeSet<_> = origins.into_iter().filter_map(Self::run).collect();
        if runs.len() <= 1 {
            return Ok(());
        }
        let runs: Vec<_> = runs.iter().map(|run| format!("`{run}`")).collect();
        Err(format!(
            "the rules come from more than one run: {}. A file has rules of one run at most",
            runs.join(", ")
        ))
    }
}

impl Answer {
    /// What the prover has said. Everything but a proof is something else than
    /// [`Answer::Proved`].
    ///
    /// The file has one word for the method. So it is an error if the two questions about
    /// a rule were proved in different ways, and nothing is stored. With `steps`, the same word
    /// is right for both.
    pub fn new(decision: &Result<Decision, String>, steps: Option<&Steps>) -> Result<Self, String> {
        let answer = Self::in_one_way(decision, steps)?;
        Self::check_ways(decision, steps)?;
        Ok(answer)
    }

    /// Whether both questions were proved in the same way, see [`Self::new`].
    pub(crate) fn check_ways(
        decision: &Result<Decision, String>,
        steps: Option<&Steps>,
    ) -> Result<(), String> {
        if steps.is_none()
            && let Ok(decision) = decision
            && let Some(Ok((prover::Answer::Proved, times))) = &decision.stack_pointer
            && times.method() != decision.times.method()
        {
            return Err(
                "bits proved the rule and whole numbers its answer about the stack pointer, or \
                 the other way round, which the file with the proofs cannot say"
                    .into(),
            );
        }
        Ok(())
    }

    /// Like [`Self::new`], but takes the way of the rule for both questions. That is enough
    /// to compare it with a stored answer. It is not for the file, unless a stored `wrong` or
    /// `not-sp` wins.
    pub(crate) fn in_one_way(
        decision: &Result<Decision, String>,
        steps: Option<&Steps>,
    ) -> Result<Self, String> {
        let decision = match decision {
            Ok(decision) => decision,
            // One of the two has shown that the rule is wrong, or is wrong itself.
            Err(error) if prover::is_contradiction(error) => return Ok(Self::Wrong),
            Err(_) => return Ok(Self::Error),
        };
        Ok(match &decision.answer {
            prover::Answer::Proved => {
                let method = decision.times.method();
                let method = method.ok_or("a proof without the solver")?;
                let stack_pointer = decision.stack_pointer.as_ref();
                Self::Proved {
                    way: steps.map_or(Way::Alone(method), |_| Way::InSteps),
                    stack_pointer: stack_pointer.map(|asked| match asked {
                        Ok((answer, _)) => answer.for_stack_pointer(),
                        // A contradiction. The rule itself is still proved.
                        Err(_) => StackPointer::MustNot,
                    }),
                }
            }
            prover::Answer::Wrong(_) => Self::Wrong,
            prover::Answer::Unknown(_) => Self::Unknown,
            prover::Answer::Unsupported(_) => Self::Unsupported,
        })
    }

    /// What it says in the file, for a proof without the details.
    pub fn word(self) -> &'static str {
        match self {
            Self::Proved { .. } => "proved",
            Self::Wrong => "wrong",
            Self::Unknown => "unknown",
            Self::Unsupported => "unsupported",
            Self::Error => "error",
            Self::UnknownNotSp => "unknown not-sp",
            Self::UnsupportedNotSp => "unsupported not-sp",
            Self::ErrorNotSp => "error not-sp",
        }
    }

    /// Whether a proof answers everything. `is_open` says whether there is a question
    /// about the stack pointer.
    pub fn is_complete(self, is_open: bool) -> bool {
        let Self::Proved { stack_pointer, .. } = self else {
            return false;
        };
        match stack_pointer {
            None => !is_open,
            Some(StackPointer::Unknown) => false,
            Some(StackPointer::May | StackPointer::MustNot) => is_open,
        }
    }

    /// The answer about the stack pointer, also if the rule is not proved any more.
    fn stack_pointer(self) -> Option<StackPointer> {
        match self {
            Self::Proved { stack_pointer, .. } => stack_pointer,
            Self::UnknownNotSp | Self::UnsupportedNotSp | Self::ErrorNotSp => {
                Some(StackPointer::MustNot)
            }
            Self::Wrong | Self::Unknown | Self::Unsupported | Self::Error => None,
        }
    }

    /// This proof with `sp-unknown` in place of `sp`, if the rule was proved again as `new`,
    /// where that question has no answer.
    pub(crate) fn without_may(self, new: Self) -> Option<Self> {
        match self {
            Self::Proved {
                way,
                stack_pointer: Some(StackPointer::May),
            } if new.stack_pointer() == Some(StackPointer::Unknown) => Some(Self::Proved {
                way,
                stack_pointer: Some(StackPointer::Unknown),
            }),
            _ => None,
        }
    }

    /// Whether the file can have this answer after a contradiction. It never keeps the
    /// other one of the two.
    pub(crate) fn can_be_contradicted(self) -> bool {
        self == Self::Wrong || self.stack_pointer() == Some(StackPointer::MustNot)
    }

    /// Whether two answers to the same question cannot both be right. A missing answer
    /// contradicts nothing.
    pub fn contradicts(self, other: Self) -> bool {
        use StackPointer::{May, MustNot};
        match (self, other) {
            (Self::Proved { .. }, Self::Wrong) | (Self::Wrong, Self::Proved { .. }) => true,
            _ => matches!(
                (self.stack_pointer(), other.stack_pointer()),
                (Some(May), Some(MustNot)) | (Some(MustNot), Some(May))
            ),
        }
    }

    /// This answer after `not-sp`, which stays.
    pub(crate) fn with_not_sp(self) -> Self {
        match self {
            Self::Proved { way, .. } => Self::Proved {
                way,
                stack_pointer: Some(StackPointer::MustNot),
            },
            _ => {
                let mut missing = MISSING.iter();
                let missing = missing.find(|(missing, _)| *missing == self);
                missing.map_or(self, |(_, not_sp)| *not_sp)
            }
        }
    }

    /// Which answer the file keeps if a rule was asked again. `stored` was there before, if
    /// it was for exactly the same question.
    ///
    /// The caller passes no `stored` answer if the rule, the prover, the specification or Z3
    /// has changed. Until then, `wrong` stays: if somebody overlooks one alarm, the next one
    /// comes, and no compiler uses the rule. In the same way, `not-sp` stays, in a proof and
    /// without one. A missing answer keeps nothing back.
    pub(crate) fn kept(stored: Option<Self>, new: Self) -> Self {
        let not_sp = Some(StackPointer::MustNot);
        let is_not_sp = stored.and_then(Self::stack_pointer) == not_sp;
        match new {
            _ if stored == Some(Self::Wrong) => Self::Wrong,
            _ if is_not_sp => new.with_not_sp(),
            _ => new,
        }
    }
}

const STACK_POINTER: [(StackPointer, &str); 3] = [
    (StackPointer::May, "sp"),
    (StackPointer::MustNot, "not-sp"),
    (StackPointer::Unknown, "sp-unknown"),
];

/// See [`Entry::contradicted`].
const CONTRADICTED: &str = "contradicted";

/// The word of a value, in a list with one for each.
fn word<T: Copy + PartialEq>(all: &[(T, &'static str)], value: T) -> &'static str {
    let mut all = all.iter();
    let found = all.find(|(known, _)| *known == value);
    found.expect("the list has every value").1
}

fn named<T: Copy>(all: &[(T, &str)], word: &str) -> Option<T> {
    let mut all = all.iter();
    all.find(|(_, known)| *known == word)
        .map(|(value, _)| *value)
}

impl Display for ProofFile {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        let Versions {
            prover,
            isa,
            abi,
            z3,
        } = &self.versions;
        writeln!(f, "prover {prover} isa {isa} abi {abi} z3 {z3}")?;
        for entry in &self.entries {
            write!(f, "{} {} {}", entry.name, entry.hash, entry.answer.word())?;
            if let Answer::Proved { way, stack_pointer } = entry.answer {
                write!(f, " {}", way.word())?;
                if let Some(answer) = stack_pointer {
                    write!(f, " {}", word(&STACK_POINTER, answer))?;
                }
            }
            if entry.contradicted {
                write!(f, " {CONTRADICTED}")?;
            }
            writeln!(f, " {}", entry.origin)?;
            if let Some(steps) = &entry.steps {
                write!(f, "{steps}")?;
            }
        }
        Ok(())
    }
}

impl ProofFile {
    pub(crate) fn check_one_run(&self) -> Result<(), String> {
        Origin::check_one_run(self.entries.iter().map(|entry| &entry.origin))
    }

    /// Reads a file. Refuses it if anything in it is not as [`Self::save`] writes it.
    pub fn read(text: &str) -> Result<Self, String> {
        // Without this, the last word could be only a part of one.
        if !text.ends_with('\n') {
            return Err("the file is cut off, because its last line has no end".into());
        }
        let mut lines = (1..).zip(text.lines());
        let (_, first) = lines.next().ok_or("the file is empty")?;
        let words: Vec<_> = first.split(' ').collect();
        let ["prover", prover, "isa", isa, "abi", abi, "z3", z3] = words[..] else {
            return Err("line 1: expected `prover HASH isa HASH abi HASH z3 VERSION`".into());
        };
        let versions = Versions {
            prover: read_hash(prover).map_err(|error| format!("line 1: {error}"))?,
            isa: read_hash(isa).map_err(|error| format!("line 1: {error}"))?,
            abi: read_hash(abi).map_err(|error| format!("line 1: {error}"))?,
            z3: z3.into(),
        };
        let mut entries: Vec<Entry> = vec![];
        for (number, line) in lines {
            // The name of a rule never begins with a space.
            if line.starts_with(' ') {
                let entry = entries.last_mut();
                let entry = entry.ok_or_else(|| format!("line {number}: steps without a rule"))?;
                let steps = entry.steps.get_or_insert(Steps(String::new()));
                steps.0 += &format!("{line}\n");
                continue;
            }
            let entry = read_entry(line).map_err(|error| format!("line {number}: {error}"))?;
            if entries.iter().any(|other| other.name == entry.name) {
                return Err(format!("line {number}: {} is there twice", entry.name));
            }
            entries.push(entry);
        }
        for entry in &entries {
            entry.check_steps()?;
        }
        let file = Self { versions, entries };
        // For everything that nobody thought of above, such as other line ends.
        if file.to_string() != text {
            return Err("the file is not as `vb prove` writes it".into());
        }
        Ok(file)
    }

    /// Replaces the file. If the program or the computer stops meanwhile, the whole old
    /// file or the whole new one is there.
    ///
    /// It is an error if the rules come from more than one run, or if a line would not say
    /// whether its proof has steps. Then the old file stays.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        self.check_one_run().map_err(io::Error::other)?;
        let mut entries = self.entries.iter();
        entries
            .try_for_each(Entry::check_steps)
            .map_err(io::Error::other)?;
        replace(path, &self.to_string())
    }
}

fn read_hash(text: &str) -> Result<String, String> {
    let is_digit = |c: char| c.is_ascii_digit() || ('a'..='f').contains(&c);
    match text.len() == 64 && text.chars().all(is_digit) {
        true => Ok(text.into()),
        false => Err(format!("`{text}` is not a hash of 64 hexadecimal digits")),
    }
}

fn read_entry(line: &str) -> Result<Entry, String> {
    let words: Vec<_> = line.split(' ').collect();
    let [name, hash, answer, details @ .., origin] = &words[..] else {
        return Err(format!("`{line}` is not the entry of a rule"));
    };
    let (contradicted, details) = match details {
        [details @ .., CONTRADICTED] => (true, details),
        details => (false, details),
    };
    let answer = match (*answer, details) {
        ("proved", [way, details @ ..]) => {
            let way =
                Way::named(way).ok_or_else(|| format!("`{way}` is no way to prove a rule"))?;
            let stack_pointer = match details {
                [] => None,
                [word] => Some(
                    named(&STACK_POINTER, word)
                        .ok_or_else(|| format!("`{word}` is no answer about the stack pointer"))?,
                ),
                _ => return Err(format!("`{line}` has too many words")),
            };
            Answer::Proved { way, stack_pointer }
        }
        ("proved", []) => return Err(format!("`{line}` does not say how the rule is proved")),
        (word, []) => {
            let others = [
                Answer::Wrong,
                Answer::Unknown,
                Answer::Unsupported,
                Answer::Error,
            ];
            let mut others = others.into_iter();
            let answer = others.find(|answer| answer.word() == word);
            answer.ok_or_else(|| format!("`{word}` is no answer of the prover"))?
        }
        (word, details) => {
            let words = format!("{word} {}", details.join(" "));
            let mut known = MISSING.iter().map(|(_, not_sp)| *not_sp);
            let known = known.find(|answer| answer.word() == words);
            known.ok_or_else(|| format!("`{line}` has too many words"))?
        }
    };
    if contradicted && !answer.can_be_contradicted() {
        return Err(format!(
            "`{line}` has another answer than `wrong` or `not-sp` after a contradiction"
        ));
    }
    Ok(Entry {
        name: (*name).into(),
        hash: read_hash(hash)?,
        answer,
        // They come in the next lines.
        steps: None,
        contradicted,
        origin: read_origin(origin)?,
    })
}

fn read_origin(word: &str) -> Result<Origin, String> {
    let is_part = |part: &str| {
        let is_plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
        !part.is_empty() && part.chars().all(is_plain)
    };
    let is_run = |name: &str| match name.split_once('/') {
        Some((run, optimization)) => is_part(run) && is_part(optimization),
        None => is_part(name),
    };
    match word.split_once(':') {
        None if word == "hand-written" => Ok(Origin::HandWritten),
        Some(("search", run)) if is_run(run) => Ok(Origin::Search(run.into())),
        Some(("llm", run)) if is_run(run) => Ok(Origin::Llm(run.into())),
        _ => Err(format!("`{word}` is no origin of a rule")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn proved(stack_pointer: Option<StackPointer>) -> Answer {
        Answer::Proved {
            way: Way::Alone(Method::Bits),
            stack_pointer,
        }
    }

    const ALL: [Answer; 11] = [
        proved(None),
        proved(Some(StackPointer::May)),
        proved(Some(StackPointer::MustNot)),
        proved(Some(StackPointer::Unknown)),
        Answer::Wrong,
        Answer::Unknown,
        Answer::Unsupported,
        Answer::Error,
        // The prover never says these itself.
        Answer::UnknownNotSp,
        Answer::UnsupportedNotSp,
        Answer::ErrorNotSp,
    ];

    /// Each other pair is compatible, because one of the two is only a missing answer.
    #[test]
    fn only_two_answers_contradict_each_other() {
        let [none, may, must_not, no_answer, wrong, ..] = ALL;
        let pairs = [
            (none, wrong),
            (may, wrong),
            (must_not, wrong),
            (no_answer, wrong),
            (may, must_not),
            (may, Answer::UnknownNotSp),
            (may, Answer::UnsupportedNotSp),
            (may, Answer::ErrorNotSp),
        ];
        for a in ALL {
            for b in ALL {
                let expected = pairs.contains(&(a, b)) || pairs.contains(&(b, a));
                assert_eq!(a.contradicts(b), expected, "{a:?}, then {b:?}");
            }
        }
        // The way does not matter.
        let whole_numbers = Answer::Proved {
            way: Way::Alone(Method::WholeNumbers),
            stack_pointer: Some(StackPointer::May),
        };
        assert!(must_not.contradicts(whole_numbers) && !may.contradicts(whole_numbers));
    }

    /// The answers after each other, all for the same question.
    fn kept_after(answers: &[Answer]) -> Answer {
        let mut answers = answers.iter();
        let first = Answer::kept(None, *answers.next().unwrap());
        answers.fold(first, |stored, new| Answer::kept(Some(stored), *new))
    }

    #[test]
    fn wrong_stays() {
        let [none, may, must_not, no_answer, wrong, ..] = ALL;
        for other in ALL {
            assert_eq!(kept_after(&[wrong, other]), wrong, "{other:?}");
            assert_eq!(kept_after(&[other, wrong]), wrong, "{other:?}");
            // No answer in between makes anybody forget it.
            assert_eq!(kept_after(&[wrong, other, none]), wrong, "{other:?}");
        }
        for answers in [
            &[must_not, may][..],
            &[may, must_not],
            &[must_not, may, may],
            &[must_not, no_answer, may],
        ] {
            assert_eq!(kept_after(answers), must_not, "{answers:?}");
        }
        // Without a proof, `not-sp` stays too, and no order makes `sp` of it.
        for (missing, not_sp) in MISSING {
            for (answers, expected) in [
                (&[must_not, missing][..], not_sp),
                (&[must_not, missing, missing], not_sp),
                (&[must_not, Answer::Error, missing], not_sp),
                (&[may, must_not, missing], not_sp),
                (&[must_not, missing, may], must_not),
                (&[must_not, missing, missing, may, may], must_not),
                (&[must_not, missing, must_not], must_not),
                (&[must_not, missing, no_answer], must_not),
                (&[must_not, missing, wrong], wrong),
                // These are forgotten.
                (&[may, missing], missing),
                (&[no_answer, missing], missing),
                (&[none, missing], missing),
            ] {
                assert_eq!(kept_after(answers), expected, "{answers:?}");
            }
        }
        // The way is that of the last proof.
        let with = |stack_pointer| Answer::Proved {
            way: Way::Alone(Method::WholeNumbers),
            stack_pointer,
        };
        let kept = kept_after(&[must_not, with(Some(StackPointer::May))]);
        assert_eq!(kept, with(Some(StackPointer::MustNot)));
    }

    /// Otherwise the file could not be read again.
    #[test]
    fn a_contradiction_never_keeps_the_better_answer() {
        for stored in ALL {
            for new in ALL {
                let kept = Answer::kept(Some(stored), new);
                if stored.contradicts(new) {
                    assert!(kept.can_be_contradicted(), "{stored:?}, then {new:?}");
                }
                // An earlier contradiction can stay with every later answer.
                if stored.can_be_contradicted() {
                    assert!(kept.can_be_contradicted(), "{stored:?}, then {new:?}");
                }
            }
        }
        let [none, may, must_not, no_answer, wrong, ..] = ALL;
        assert!(wrong.can_be_contradicted() && must_not.can_be_contradicted());
        for answer in [none, may, no_answer, Answer::Unknown, Answer::Error] {
            assert!(!answer.can_be_contradicted(), "{answer:?}");
        }
    }

    /// Correct rules must not be refused because an earlier attempt had no answer.
    #[test]
    fn a_missing_answer_never_blocks_a_proof() {
        let [none, may, must_not, no_answer, ..] = ALL;
        let missing = MISSING.map(|(missing, _)| missing);
        for proof in [none, may, must_not] {
            for first in missing {
                assert_eq!(kept_after(&[first, proof]), proof, "{first:?}");
                assert!(!first.contradicts(proof), "{first:?}");
            }
        }
        for proof in [may, must_not] {
            assert_eq!(kept_after(&[no_answer, proof]), proof);
            assert!(!no_answer.contradicts(proof));
        }
    }
}
