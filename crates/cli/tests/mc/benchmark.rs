//! The list of benchmark programs, `tests/benchmark.txt`.
use std::collections::HashSet;

const LIST: &str = include_str!("../../../../tests/benchmark.txt");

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
}

/// The programs of a suite in the list, sorted.
fn programs(suite: &str) -> Vec<&'static str> {
    let groups = read(LIST).unwrap_or_else(|error| panic!("{error}"));
    let programs = groups.into_iter().flat_map(|group| group.programs);
    let programs = programs.filter(|program| program.suite == suite);
    let mut names: Vec<_> = programs.map(|program| program.name).collect();
    names.sort();
    names
}

/// Checks that the list has exactly the programs of a suite that were downloaded.
pub fn check_programs(suite: &str, present: &[&str]) {
    let mut present = present.to_vec();
    present.sort();
    let listed = programs(suite);
    assert_eq!(
        listed, present,
        "tests/benchmark.txt has other programs of {suite}"
    );
}

/// The list explains its format.
fn read(list: &str) -> Result<Vec<Group<'_>>, String> {
    let mut groups: Vec<Group> = vec![];
    let mut group_names = HashSet::new();
    let mut program_names = HashSet::new();
    let lines = list.lines().filter(|line| !line.starts_with('#'));
    for line in lines.filter(|line| !line.is_empty()) {
        let error = |problem: &str| Err(format!("{problem}: {line}"));
        if line.starts_with(' ') {
            let words: Vec<_> = line.split_whitespace().collect();
            let [suite, name] = words[..] else {
                return error("not a program");
            };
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
            group.programs.push(Program { suite, name });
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
    let count = |suite| programs(suite).len();
    assert_eq!(SUITES.map(count), [19, 55]);
    assert_eq!(groups.len(), 42);
}

#[test]
fn groups_are_read() {
    let list = "# a comment\n\ninteger: AES, twice\n  Embench a\n  TACLeBench a\n\
                \nfloating point: b\n  TACLeBench b\n";
    let program = |suite, name| Program { suite, name };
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
        ("  Embench a\n", "no group:   Embench a"),
        ("integer: a\n", "no programs: a"),
        ("integer: a\ninteger: b\n  Embench b\n", "no programs: a"),
        ("vector: a\n  Embench a\n", "not a group: vector: a"),
        ("integer: \n  Embench a\n", "not a group: integer: "),
        ("integer:  a\n  Embench a\n", "not a group: integer:  a"),
        ("integer: a\n  Embench\n", "not a program:   Embench"),
        (
            "integer: a\n  Embench a big-endian\n",
            "not a program:   Embench a big-endian",
        ),
        ("integer: a\n  Other a\n", "unknown suite:   Other a"),
        (
            "integer: a\n  Embench a\ninteger: b\n  Embench a\n",
            "listed twice:   Embench a",
        ),
        (
            "integer: a\n  Embench a\ninteger: a\n  Embench b\n",
            "listed twice: integer: a",
        ),
    ] {
        assert_eq!(read(list), Err(expected.to_owned()));
    }
}

#[test]
#[should_panic(expected = "tests/benchmark.txt has other programs of TACLeBench")]
fn other_names_are_noticed() {
    let mut present = programs("TACLeBench");
    let mpeg2 = present.iter_mut().find(|name| **name == "mpeg2");
    *mpeg2.unwrap() = "mpeg3";
    check_programs("TACLeBench", &present);
}
