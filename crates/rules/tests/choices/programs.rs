//! All short rules for `toytiny`, or for the second ISA with a register that is always 0.
//!
//! A rule is instructions and a pattern. The instructions are all of one or two that
//! can be written down. The patterns are what these calculate if each instruction does
//! its usual or its odd thing. So one of them is right for some choice of registers,
//! and wrong for the others if the instruction cares. That is what a mistake about
//! registers needs.
use std::fmt::{self, Display, Formatter};

use toy_isas::toytiny::{Kind, ODD, WITH_ZERO, When, odd_with_zero};

/// A calculation, as text for a rule and as a number.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Term {
    Leaf(&'static str),
    One,
    Sub(Box<Term>, Box<Term>),
    Add(Box<Term>, Box<Term>),
    /// The lowest two bits.
    Low(Box<Term>),
}

impl Display for Term {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        match self {
            Self::Leaf(name) => f.write_str(name),
            Self::One => f.write_str("1"),
            Self::Sub(a, b) => write!(f, "(sub {a} {b})"),
            Self::Add(a, b) => write!(f, "(add {a} {b})"),
            Self::Low(a) => write!(f, "(and {a} 3)"),
        }
    }
}

impl Term {
    pub fn value(&self, leaf: &impl Fn(&str) -> u32) -> u32 {
        match self {
            Self::Leaf(name) => leaf(name),
            Self::One => 1,
            Self::Sub(a, b) => a.value(leaf).wrapping_sub(b.value(leaf)),
            Self::Add(a, b) => a.value(leaf).wrapping_add(b.value(leaf)),
            Self::Low(a) => a.value(leaf) & 3,
        }
    }
}

/// Compares only the lowest two bits, because the tests never set others.
fn undefined_unless(pattern: &str, comparison: &str, a: &str, b: &str) -> String {
    format!("(add {pattern} (and (divu 1 ({comparison} (and {a} 3) (and {b} 3))) 0))")
}

/// For which inputs the behavior of a pattern is defined.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Domain {
    All,
    Different(&'static str, &'static str),
    Equal(&'static str, &'static str),
}

impl Domain {
    pub fn contains(self, leaf: &impl Fn(&str) -> u32) -> bool {
        match self {
            Self::All => true,
            Self::Different(a, b) => leaf(a) != leaf(b),
            Self::Equal(a, b) => leaf(a) == leaf(b),
        }
    }
}

/// One instruction. `rd` is `[old, new]`, and `old` is there if it is read.
#[derive(Clone, Copy, Debug)]
pub struct Line {
    pub kind: Kind,
    pub when: When,
    name: &'static str,
    old: Option<&'static str>,
    new: Option<&'static str>,
    a: &'static str,
    b: Option<&'static str>,
}

impl Display for Line {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        f.write_str(&self.name.to_uppercase())?;
        match (self.old, self.new) {
            (Some(old), Some(new)) => write!(f, " rd={old} -> {new}")?,
            (None, Some(new)) => write!(f, " rd={new}")?,
            _ => {}
        }
        write!(f, " ra={}", self.a)?;
        self.b.map_or(Ok(()), |b| write!(f, " rb={b}"))
    }
}

fn is_fixed(name: &str) -> bool {
    !name.starts_with('$')
}

impl Line {
    fn reads(&self) -> impl Iterator<Item = &'static str> {
        let implicit = match self.kind {
            Kind::ReadsR1 | Kind::AccumulateR1 | Kind::ComparesSp => Some("r1"),
            _ => None,
        };
        [self.old, Some(self.a), self.b, implicit]
            .into_iter()
            .flatten()
    }

    /// Where the result goes.
    fn target(&self) -> &'static str {
        self.new.unwrap_or("r1")
    }

    /// Whether it replaces the value of a fixed register that it also reads.
    fn replaces_what_it_reads(&self) -> bool {
        self.old.is_some_and(|old| {
            let mut others = self.reads().skip(1);
            is_fixed(self.target()) && old != self.target() && others.any(|r| r == self.target())
        })
    }

    /// What it calculates from the values of its operands. If it replaces a register
    /// that it reads, `reads_new` says which value it gets.
    fn term(&self, value: &impl Fn(&str) -> Term, is_odd: bool, reads_new: bool) -> Term {
        let read = |name: &str| match self.old {
            Some(old) if reads_new && name == self.target() => value(old),
            _ => value(name),
        };
        let boxed = |name: Option<&str>| Box::new(read(name.expect("the kind has it")));
        let a = || boxed(Some(self.a));
        let old = || Box::new(value(self.old.expect("the kind has it")));
        if is_odd {
            if let Kind::ComparesSp = self.kind {
                let sum = Term::Add(old(), a());
                return Term::Low(Box::new(Term::Sub(Box::new(sum), boxed(self.b))));
            }
            if let Kind::Add = self.kind {
                let sum = Term::Add(a(), boxed(self.b));
                return Term::Low(Box::new(Term::Add(Box::new(sum), Box::new(Term::One))));
            }
            return Term::Low(boxed(self.b.or(Some(self.a))));
        }
        Term::Low(Box::new(match self.kind {
            Kind::Plain
            | Kind::Distinct
            | Kind::Narrow
            | Kind::NarrowFirst
            | Kind::WritesFlag
            | Kind::Ignore
            | Kind::WritesR1 => Term::Sub(a(), boxed(self.b)),
            Kind::Add => Term::Add(a(), boxed(self.b)),
            Kind::Accumulate => Term::Sub(Box::new(Term::Add(old(), boxed(self.b))), a()),
            Kind::NamesSp | Kind::ComparesSp => *old(),
            Kind::ReadsR1 => Term::Sub(a(), boxed(Some("r1"))),
            Kind::AccumulateR1 => Term::Sub(Box::new(Term::Add(old(), a())), boxed(Some("r1"))),
        }))
    }
}

/// `mov` is no odd instruction, but the usual way to have a value twice.
const MOV: (&str, Kind, When) = ("mov", Kind::Plain, When::Never);

/// Every instruction with these operands. New values of the pattern get their names in
/// order, so that no two rules differ only in names.
fn lines(
    instructions: &[(&'static str, Kind, When)],
    known: &[&'static str],
    targets: &[&'static str],
) -> Vec<(Line, Vec<&'static str>)> {
    let mut found = vec![];
    for &(name, kind, when) in instructions {
        let names_sp = matches!(kind, Kind::NamesSp | Kind::ComparesSp);
        let reads_old =
            names_sp || matches!(kind, Kind::Accumulate | Kind::Ignore | Kind::AccumulateR1);
        let reads_r1 = matches!(kind, Kind::ReadsR1 | Kind::AccumulateR1);
        let has_b = name != "mov" && !reads_r1 && !matches!(kind, Kind::NamesSp);
        let targets = match kind {
            Kind::WritesR1 => vec![None],
            // The others are fixed registers that it cannot name.
            Kind::NamesSp | Kind::ComparesSp => targets
                .iter()
                .filter(|name| !is_fixed(name))
                .map(|name| Some(*name))
                .collect(),
            _ => targets.iter().copied().map(Some).collect(),
        };
        let sources = |known: &[&'static str], is_there: bool| -> Vec<_> {
            if !is_there {
                return vec![(None, known.to_vec())];
            }
            let new = ["$a", "$b", "$c", "$d"]
                .into_iter()
                .find(|name| !known.contains(name));
            let all = known.iter().copied().chain(new);
            let all = all.map(|name| {
                let mut known = known.to_vec();
                if !known.contains(&name) {
                    known.push(name);
                }
                (Some(name), known)
            });
            all.collect()
        };
        for new in targets {
            let mut olds = sources(known, reads_old);
            if reads_old {
                // Most operands cannot name it, but LLVM can copy it.
                olds.push((Some("sp"), known.to_vec()));
            }
            for (old, known) in olds {
                let others = match names_sp {
                    true => vec![(Some("sp"), known)],
                    false => sources(&known, true),
                };
                for (a, known) in others {
                    for (b, known) in sources(&known, has_b) {
                        let a = a.expect("it is there");
                        found.push((
                            Line {
                                kind,
                                when,
                                name,
                                old,
                                new,
                                a,
                                b,
                            },
                            known,
                        ));
                    }
                }
            }
        }
    }
    found
}

#[derive(Clone, Debug)]
pub struct Program {
    pub lines: Vec<Line>,
    /// The fixed register with the result.
    pub into: Option<&'static str>,
}

/// Which programs there are.
pub struct Size {
    /// The instructions of programs with one of them, and the first and second ones of
    /// programs with two.
    pub only: Vec<&'static str>,
    pub pairs: Vec<[Vec<&'static str>; 2]>,
    /// How many instructions with an odd case, besides others.
    pub odd: usize,
    /// How many fixed registers a program can name. An instruction that uses `r1` by
    /// itself does not name it. One more is possible if an instruction changes its
    /// value and writes the result to another fixed register, as in `rd=r2 -> r1`. The
    /// stack pointer is not counted either.
    pub fixed: usize,
    /// How many other values the pattern can have.
    pub values: usize,
    /// Whether the rules are for the ISA in which `r1` is always 0.
    pub has_zero: bool,
}

/// The registers that a program can name. `r1` is the odd one.
const FIXED: [&str; 2] = ["r1", "r2"];

impl Size {
    fn contains(&self, program: &Program) -> bool {
        let is_odd = |line: &&Line| !matches!(line.when, When::Never);
        let named = program.lines.iter().flat_map(|line| {
            let moves =
                |old: &&str| is_fixed(old) && is_fixed(line.target()) && *old != line.target();
            let old = line.old.filter(|old| !moves(old));
            [old, line.new, Some(line.a), line.b]
        });
        let mut fixed: Vec<_> = named.flatten().filter(|name| *name != "sp").collect();
        fixed.sort_unstable();
        fixed.dedup();
        let values = fixed
            .iter()
            .filter(|name| ["$a", "$b", "$c", "$d"].contains(name))
            .count();
        fixed.retain(|name| is_fixed(name));
        program.lines.iter().filter(is_odd).count() <= self.odd
            && fixed.len() <= self.fixed
            && values <= self.values
    }

    pub fn all() -> Self {
        let odd = ODD.iter().map(|(name, ..)| *name);
        let all: Vec<_> = ["mov"].into_iter().chain(odd).collect();
        Self {
            only: all.clone(),
            pairs: vec![[all.clone(), all]],
            odd: 1,
            fixed: 1,
            values: 2,
            has_zero: false,
        }
    }

    /// For the ISA in which `r1` is always 0. No program names `r1`, also not by itself,
    /// so only the compiler can put an operand there.
    pub fn with_zero() -> Self {
        let uses_r1 = |kind| {
            matches!(
                kind,
                Kind::ReadsR1 | Kind::AccumulateR1 | Kind::ComparesSp | Kind::WritesR1
            )
        };
        let odd = odd_with_zero().filter(|(_, kind, _)| !uses_r1(*kind));
        let all: Vec<_> = ["mov"]
            .into_iter()
            .chain(odd.map(|(name, ..)| name))
            .collect();
        Self {
            only: all.clone(),
            pairs: vec![
                [
                    vec!["mov", "sub"],
                    vec!["add", "add_b1", "acc_a1", "acc_d1"],
                ],
                [vec!["add", "acc_d1"], vec!["mov", "sub"]],
            ],
            fixed: 0,
            has_zero: true,
            ..Self::all()
        }
    }

    /// All programs of one and two instructions, in which each instruction has a use.
    /// Calls `found` for each, because all of them together need much memory.
    pub fn programs(&self, mut found: impl FnMut(Program)) {
        let mut found = |program: Program| {
            if self.contains(&program) {
                found(program);
            }
        };
        let named = |names: &[&str]| -> Vec<_> {
            let all = [MOV].into_iter().chain(ODD).chain(WITH_ZERO);
            all.filter(|(name, ..)| names.contains(name)).collect()
        };
        for (line, _) in lines(
            &named(&self.only),
            &FIXED,
            &[&["$dst"], &FIXED[..]].concat(),
        ) {
            found(Program::new(vec![line]));
        }
        let targets = [&["$t"], &FIXED[..]].concat();
        let pairs = self.pairs.iter().flat_map(|[first, second]| {
            let firsts = lines(&named(first), &FIXED, &targets);
            firsts.into_iter().map(move |first| (first, second))
        });
        for ((first, mut known), seconds) in pairs {
            let is_result = is_fixed(first.target());
            if !is_result {
                known.push("$t");
            }
            // After a result, the second instruction can only write what nobody reads,
            // or replace the result.
            let targets = match is_result {
                true => vec!["$u", first.target()],
                false => [&["$dst"], &FIXED[..]].concat(),
            };
            for (second, _) in lines(&named(seconds), &known, &targets) {
                let uses_first = second.reads().any(|place| place == first.target());
                if uses_first || second.target() == "$u" {
                    found(Program::new(vec![first, second]));
                }
            }
        }
    }
}

impl Program {
    fn new(lines: Vec<Line>) -> Self {
        let into = lines.iter().map(Line::target).find(|name| is_fixed(name));
        Self { lines, into }
    }

    /// The values of the pattern, also fixed registers.
    pub fn inputs(&self) -> Vec<&'static str> {
        let mut inputs = vec![];
        let mut written = vec![];
        for line in &self.lines {
            for place in line.reads() {
                if !written.contains(&place) && !inputs.contains(&place) {
                    inputs.push(place);
                }
            }
            written.push(line.target());
        }
        inputs
    }

    /// What the program calculates if some instructions do something odd.
    pub fn terms(&self) -> Vec<Term> {
        let mut terms = vec![];
        let ways = 1 << self.lines.len();
        for (odd, new) in (0..ways).flat_map(|odd| [(odd, false), (odd, true)]) {
            let is_possible = self.lines.iter().enumerate().all(|(index, line)| {
                let is_odd = odd >> index & 1 != 0;
                !is_odd || !matches!(line.when, When::Never)
            });
            let replaces = self.lines.iter().any(Line::replaces_what_it_reads);
            if !is_possible || new && !replaces {
                continue;
            }
            let mut values: Vec<(&str, Term)> = vec![];
            for (index, line) in self.lines.iter().enumerate() {
                let value = |name: &str| {
                    let known = values.iter().rev().find(|(known, _)| *known == name);
                    known.map_or_else(|| Term::Leaf(self.leaf(name)), |(_, term)| term.clone())
                };
                let term = match line.name {
                    "mov" => value(line.a),
                    _ => line.term(&value, odd >> index & 1 != 0, new),
                };
                values.push((line.target(), term));
            }
            let result = self.into.unwrap_or("$dst");
            let result = values.into_iter().rev().find(|(name, _)| *name == result);
            let term = result.expect("a program has a result").1;
            if !terms.contains(&term) {
                terms.push(term);
            }
        }
        terms
    }

    fn leaf(&self, name: &str) -> &'static str {
        let inputs = self.inputs().into_iter();
        inputs
            .into_iter()
            .find(|input| *input == name)
            .expect("it is read")
    }

    /// Whether it is one instruction that changes the stack pointer's value in another
    /// register.
    pub fn changes_a_copy_of_sp(&self) -> bool {
        matches!(self.lines[..], [line] if line.old == Some("sp"))
    }

    /// The rule in the form of a file. Names every fixed register that is read, also if
    /// an instruction writes it first, as the rule check wants. Only the stack pointer
    /// can be read without that.
    pub fn rule(&self, term: &Term, domain: Domain) -> String {
        let mut pattern = match term {
            // A pattern must be an operation.
            Term::Leaf(name) => format!("(copy {name})"),
            _ => term.to_string(),
        };
        let mut read = self.inputs();
        let fixed = self.lines.iter().flat_map(Line::reads);
        read.extend(fixed.filter(|name| is_fixed(name)));
        for input in read {
            if input != "sp" && !pattern.contains(input) {
                pattern = format!("(add {pattern} (and {input} 0))");
            }
        }
        // Only a division by a number that is not 0 has a defined behavior.
        pattern = match domain {
            Domain::All => pattern,
            Domain::Different(a, b) => undefined_unless(&pattern, "xor", a, b),
            Domain::Equal(a, b) => undefined_unless(&pattern, "eq", a, b),
        };
        let into = self
            .into
            .map(|name| format!(" -> {name}"))
            .unwrap_or_default();
        let lines: Vec<_> = self
            .lines
            .iter()
            .map(|line| format!("\n  {line}"))
            .collect();
        format!("select it\n  {pattern}{into}{}", lines.concat())
    }
}
