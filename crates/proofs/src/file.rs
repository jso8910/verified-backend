//! The file with the proofs. Only this code writes it, so it reads nothing that it
//! would have written in another way.
use std::{
    collections::BTreeSet,
    fmt::{self, Display, Formatter},
    fs::{self, File},
    io::{self, Write},
    path::Path,
};

use prover::{Decision, Method};
use rules::stack_pointer::StackPointer;

use crate::Versions;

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
    pub origin: Origin,
}

/// The answer of the prover. Only the first one lets a rule be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Proved {
        method: Method,
        /// `None` if nobody has to ask, see `rules::stack_pointer::is_open`.
        stack_pointer: Option<StackPointer>,
    },
    Wrong,
    Unknown,
    Unsupported,
    /// The rule can never apply, or something failed. If random inputs and the solver
    /// contradict each other, the answer is [`Self::Wrong`].
    Error,
}

/// Where a rule comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    HandWritten,
    /// The search of the run with this name.
    Search(String),
    /// An LLM agent of the run with this name.
    Llm(String),
}

impl Origin {
    fn run(&self) -> Option<&str> {
        match self {
            Self::HandWritten => None,
            Self::Search(run) | Self::Llm(run) => Some(run),
        }
    }

    /// The rules of a file come from one run at most: a run uses only its own rules. The
    /// error names all runs. Hand-written rules may be beside those of a run.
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
    /// a rule were proved in different ways, and nothing is stored.
    pub fn new(decision: &Result<Decision, String>) -> Result<Self, String> {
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
                if let Some((prover::Answer::Proved, times)) = stack_pointer
                    && times.method() != Some(method)
                {
                    return Err(
                        "bits proved the rule and whole numbers its answer about the \
                                stack pointer, or the other way round, which the file with \
                                the proofs cannot say"
                            .into(),
                    );
                }
                Self::Proved {
                    method,
                    stack_pointer: stack_pointer.map(|(answer, _)| answer.for_stack_pointer()),
                }
            }
            prover::Answer::Wrong(_) => Self::Wrong,
            prover::Answer::Unknown(_) => Self::Unknown,
            prover::Answer::Unsupported(_) => Self::Unsupported,
        })
    }

    /// Its first word in the file.
    pub fn word(self) -> &'static str {
        match self {
            Self::Proved { .. } => "proved",
            Self::Wrong => "wrong",
            Self::Unknown => "unknown",
            Self::Unsupported => "unsupported",
            Self::Error => "error",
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

    /// Whether two answers to the same question cannot both be right. A missing answer
    /// contradicts nothing.
    pub fn contradicts(self, other: Self) -> bool {
        use StackPointer::{May, MustNot};
        match (self, other) {
            (Self::Proved { .. }, Self::Wrong) | (Self::Wrong, Self::Proved { .. }) => true,
            (
                Self::Proved {
                    stack_pointer: a, ..
                },
                Self::Proved {
                    stack_pointer: b, ..
                },
            ) => matches!(
                (a, b),
                (Some(May), Some(MustNot)) | (Some(MustNot), Some(May))
            ),
            _ => false,
        }
    }

    /// Which answer the file keeps if a rule was asked again. `stored` was there before, if
    /// it was for exactly the same question.
    ///
    /// The caller passes no `stored` answer if the rule, the prover, the specification or Z3
    /// has changed. Until then, `wrong` stays: if somebody overlooks one alarm, the next one
    /// comes, and no compiler uses the rule. In the same way, `not-sp` stays in a proof. A
    /// missing answer keeps nothing back.
    pub(crate) fn kept(stored: Option<Self>, new: Self) -> Self {
        match (stored, new) {
            (Some(Self::Wrong), _) => Self::Wrong,
            (
                Some(Self::Proved {
                    stack_pointer: stored @ Some(StackPointer::MustNot),
                    ..
                }),
                Self::Proved { method, .. },
            ) => Self::Proved {
                method,
                stack_pointer: stored,
            },
            _ => new,
        }
    }
}

const METHODS: [(Method, &str); 2] = [
    (Method::Bits, "bits"),
    (Method::WholeNumbers, "whole-numbers"),
];

const STACK_POINTER: [(StackPointer, &str); 3] = [
    (StackPointer::May, "sp"),
    (StackPointer::MustNot, "not-sp"),
    (StackPointer::Unknown, "sp-unknown"),
];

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
            if let Answer::Proved {
                method,
                stack_pointer,
            } = entry.answer
            {
                write!(f, " {}", word(&METHODS, method))?;
                if let Some(answer) = stack_pointer {
                    write!(f, " {}", word(&STACK_POINTER, answer))?;
                }
            }
            match &entry.origin {
                Origin::HandWritten => writeln!(f, " hand-written")?,
                Origin::Search(run) => writeln!(f, " search:{run}")?,
                Origin::Llm(run) => writeln!(f, " llm:{run}")?,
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
            let entry = read_entry(line).map_err(|error| format!("line {number}: {error}"))?;
            if entries.iter().any(|other| other.name == entry.name) {
                return Err(format!("line {number}: {} is there twice", entry.name));
            }
            entries.push(entry);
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
    /// It is an error if the rules come from more than one run. Then the old file stays.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        self.check_one_run().map_err(io::Error::other)?;
        let mut name = path.file_name().unwrap_or_default().to_owned();
        name.push(format!(".{}.new", std::process::id()));
        let new = path.with_file_name(name);
        let written = File::create(&new).and_then(|mut file| {
            file.write_all(self.to_string().as_bytes())?;
            // Otherwise the new name could be on the disk before the content.
            file.sync_all()
        });
        let replaced = written.and_then(|()| fs::rename(&new, path));
        if replaced.is_err() {
            // The first error says more than one about this file.
            let _ = fs::remove_file(&new);
        }
        replaced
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
    let answer = match (*answer, details) {
        ("proved", [method, details @ ..]) => {
            let method = named(&METHODS, method)
                .ok_or_else(|| format!("`{method}` is no way to prove a rule"))?;
            let stack_pointer = match details {
                [] => None,
                [word] => Some(
                    named(&STACK_POINTER, word)
                        .ok_or_else(|| format!("`{word}` is no answer about the stack pointer"))?,
                ),
                _ => return Err(format!("`{line}` has too many words")),
            };
            Answer::Proved {
                method,
                stack_pointer,
            }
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
        _ => return Err(format!("`{line}` has too many words")),
    };
    Ok(Entry {
        name: (*name).into(),
        hash: read_hash(hash)?,
        answer,
        origin: read_origin(origin)?,
    })
}

fn read_origin(word: &str) -> Result<Origin, String> {
    let is_run = |run: &str| {
        let is_part = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
        !run.is_empty() && run.chars().all(is_part)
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
            method: Method::Bits,
            stack_pointer,
        }
    }

    const ALL: [Answer; 8] = [
        proved(None),
        proved(Some(StackPointer::May)),
        proved(Some(StackPointer::MustNot)),
        proved(Some(StackPointer::Unknown)),
        Answer::Wrong,
        Answer::Unknown,
        Answer::Unsupported,
        Answer::Error,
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
        ];
        for a in ALL {
            for b in ALL {
                let expected = pairs.contains(&(a, b)) || pairs.contains(&(b, a));
                assert_eq!(a.contradicts(b), expected, "{a:?}, then {b:?}");
            }
        }
        // The way does not matter.
        let whole_numbers = Answer::Proved {
            method: Method::WholeNumbers,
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
        // The way is that of the last proof.
        let with = |stack_pointer| Answer::Proved {
            method: Method::WholeNumbers,
            stack_pointer,
        };
        let kept = kept_after(&[must_not, with(Some(StackPointer::May))]);
        assert_eq!(kept, with(Some(StackPointer::MustNot)));
    }

    /// Correct rules must not be refused because an earlier attempt had no answer.
    #[test]
    fn a_missing_answer_never_blocks_a_proof() {
        let [none, may, must_not, no_answer, _, missing @ ..] = ALL;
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
