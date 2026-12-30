//! The list of benchmark programs, `tests/benchmark.txt`.
use std::collections::HashSet;

pub const LIST: &str = include_str!("../../../tests/benchmark.txt");

const SUITES: [&str; 2] = ["Embench", "TACLeBench"];

/// What most of the time of a group goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arithmetic {
    Integer,
    FloatingPoint,
}

/// Programs that do nearly the same thing.
#[derive(Debug, PartialEq, Eq)]
pub struct Group<'a> {
    pub name: &'a str,
    pub arithmetic: Arithmetic,
    pub programs: Vec<Program<'a>>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Program<'a> {
    pub suite: &'a str,
    pub name: &'a str,
    /// How many instructions it executed, over all ISAs and levels.
    pub instructions: Instructions,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Instructions {
    pub smallest: u64,
    pub largest: u64,
    /// The geometric mean.
    pub mean: u64,
}

/// Whether a text has the name of a suite or of a program in it. Nobody may know which
/// programs are hidden, so this makes no difference between them.
///
/// Capitals and the characters between words do not matter, so that `CRC32_loop` and
/// `aha mont64` count too. A name inside a longer word does not count, such as the one in
/// "covered".
pub fn names_program(text: &str) -> Result<bool, String> {
    let words = |text: &str| {
        let text = text.to_lowercase();
        let words = text.split(|c: char| !c.is_alphanumeric());
        let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
        format!(" {} ", words.join(" "))
    };
    let text = words(text);
    let groups = read(LIST)?;
    let mut programs = groups.iter().flat_map(|group| &group.programs);
    Ok(programs.any(|program| {
        let names = [program.suite, program.name];
        names.iter().any(|name| text.contains(&words(name)))
    }))
}

/// The programs of a suite in the list, sorted.
fn programs(suite: &str) -> Result<Vec<&'static str>, String> {
    let groups = read(LIST)?;
    let programs = groups.into_iter().flat_map(|group| group.programs);
    let programs = programs.filter(|program| program.suite == suite);
    let mut names: Vec<_> = programs.map(|program| program.name).collect();
    names.sort();
    Ok(names)
}

/// Checks that the list has exactly the programs of a suite that were downloaded.
pub fn check_programs(suite: &str, present: &[&str]) -> Result<(), String> {
    let mut present = present.to_vec();
    present.sort();
    let listed = programs(suite)?;
    if listed == present {
        return Ok(());
    }
    Err(format!(
        "tests/benchmark.txt has other programs of {suite}: {listed:?} instead of {present:?}"
    ))
}

/// The list explains its format.
pub fn read(list: &str) -> Result<Vec<Group<'_>>, String> {
    let mut groups: Vec<Group> = vec![];
    let mut group_names = HashSet::new();
    let mut program_names = HashSet::new();
    let lines = list.lines().filter(|line| !line.starts_with('#'));
    for line in lines.filter(|line| !line.is_empty()) {
        let error = |problem: &str| Err(format!("{problem}: {line}"));
        if line.starts_with(' ') {
            let words: Vec<_> = line.split_whitespace().collect();
            let [suite, name, smallest, largest, mean] = words[..] else {
                return error("not a program");
            };
            let numbers = [smallest, largest, mean].map(|word| word.parse().ok());
            let [Some(smallest), Some(largest), Some(mean)] = numbers else {
                return error("not numbers of instructions");
            };
            if smallest == 0 || !(smallest..=largest).contains(&mean) {
                return error("impossible numbers of instructions");
            }
            if !SUITES.contains(&suite) {
                return error("unknown suite");
            }
            // Both suites have a `statemate`.
            if !program_names.insert((suite, name)) {
                return error("listed twice");
            }
            let Some(group) = groups.last_mut() else {
                return error("no group");
            };
            group.programs.push(Program {
                suite,
                name,
                instructions: Instructions {
                    smallest,
                    largest,
                    mean,
                },
            });
        } else {
            let (arithmetic, name) = match line.split_once(": ") {
                Some(("integer", name)) => (Arithmetic::Integer, name),
                Some(("floating point", name)) => (Arithmetic::FloatingPoint, name),
                _ => return error("not a group"),
            };
            if name.is_empty() || name != name.trim() {
                return error("not a group");
            }
            if !group_names.insert(name) {
                return error("listed twice");
            }
            groups.push(Group {
                name,
                arithmetic,
                programs: vec![],
            });
        }
    }
    match groups.iter().find(|group| group.programs.is_empty()) {
        Some(group) => Err(format!("no programs: {}", group.name)),
        None => Ok(groups),
    }
}

#[test]
fn the_list_is_right() {
    let groups = read(LIST).unwrap();
    let count = |suite| programs(suite).unwrap().len();
    assert_eq!(SUITES.map(count), [19, 55]);
    assert_eq!(groups.len(), 42);
}

/// Which program belongs to which group, and not the numbers of instructions.
#[cfg(test)]
fn hash_of_groups(list: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut lines = vec![];
    for group in read(list).unwrap() {
        let of_program = |p: &Program| format!("{}\t{}\t{}\n", p.suite, p.name, group.name);
        lines.extend(group.programs.iter().map(of_program));
    }
    lines.sort();
    let hash = Sha256::digest(lines.concat());
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Agents see the numbers of visible programs in every run. If such a program moved to a
/// hidden group, nobody could undo that. **If this fails, do not just copy the new hash.**
/// Only the designer decides that the groups change (Q278, docs/decisions.md).
#[test]
fn the_groups_stay_as_they_are() {
    let expected = "2d1dbcb3f9de3d8fd72742aa865110faeb7922ecbdac5525469e5c76d48c0503";
    assert_eq!(hash_of_groups(LIST), expected);
}

#[test]
fn the_hash_of_the_groups_covers_only_the_groups() {
    let list = "integer: a\n  Embench x 1 9 3\n  Embench y 1 9 3\ninteger: b\n  Embench z 1 9 3\n";
    let same = |changed: &str| hash_of_groups(changed) == hash_of_groups(list);
    assert!(same(&list.replace("x 1 9 3", "x 2 8 4")));
    let moved = "integer: a\n  Embench x 1 9 3\ninteger: b\n  Embench y 1 9 3\n  Embench z 1 9 3\n";
    assert!(!same(moved));
    assert!(!same(&list.replace(": b", ": c")));
    assert!(!same(&list.replace("Embench z", "TACLeBench z")));
    assert!(!same(&format!("{list}  Embench new 1 9 3\n")));
}

#[test]
fn groups_are_read() {
    let list = "# a comment\n\ninteger: AES, twice\n  Embench a 1 9 3\n  TACLeBench a 1 9 3\n\
                \nfloating point: b\n  TACLeBench b 1 9 3\n";
    let instructions = Instructions {
        smallest: 1,
        largest: 9,
        mean: 3,
    };
    let program = |suite, name| Program {
        suite,
        name,
        instructions,
    };
    let expected = [
        Group {
            name: "AES, twice",
            arithmetic: Arithmetic::Integer,
            programs: vec![program("Embench", "a"), program("TACLeBench", "a")],
        },
        Group {
            name: "b",
            arithmetic: Arithmetic::FloatingPoint,
            programs: vec![program("TACLeBench", "b")],
        },
    ];
    assert_eq!(read(list).unwrap(), expected);
}

#[test]
fn wrong_lists_are_errors() {
    for (list, expected) in [
        ("  Embench a 1 9 3\n", "no group:   Embench a 1 9 3"),
        ("integer: a\n", "no programs: a"),
        (
            "integer: a\ninteger: b\n  Embench b 1 9 3\n",
            "no programs: a",
        ),
        ("vector: a\n  Embench a 1 9 3\n", "not a group: vector: a"),
        ("integer: \n  Embench a 1 9 3\n", "not a group: integer: "),
        (
            "integer:  a\n  Embench a 1 9 3\n",
            "not a group: integer:  a",
        ),
        ("integer: a\n  Embench\n", "not a program:   Embench"),
        (
            "integer: a\n  Embench a 1 9 3 big-endian\n",
            "not a program:   Embench a 1 9 3 big-endian",
        ),
        (
            "integer: a\n  Embench a 1 9 x\n",
            "not numbers of instructions:   Embench a 1 9 x",
        ),
        (
            "integer: a\n  Embench a 1 9 10\n",
            "impossible numbers of instructions:   Embench a 1 9 10",
        ),
        (
            "integer: a\n  Embench a 0 9 1\n",
            "impossible numbers of instructions:   Embench a 0 9 1",
        ),
        (
            "integer: a\n  Other a 1 9 3\n",
            "unknown suite:   Other a 1 9 3",
        ),
        (
            "integer: a\n  Embench a 1 9 3\ninteger: b\n  Embench a 1 9 3\n",
            "listed twice:   Embench a 1 9 3",
        ),
        (
            "integer: a\n  Embench a 1 9 3\ninteger: a\n  Embench b 1 9 3\n",
            "listed twice: integer: a",
        ),
    ] {
        assert_eq!(read(list), Err(expected.to_owned()));
    }
}

#[test]
#[should_panic(expected = "tests/benchmark.txt has other programs of TACLeBench")]
fn other_names_are_noticed() {
    let mut present = programs("TACLeBench").unwrap();
    let mpeg2 = present.iter_mut().find(|name| **name == "mpeg2");
    *mpeg2.unwrap() = "mpeg3";
    check_programs("TACLeBench", &present).unwrap();
}
