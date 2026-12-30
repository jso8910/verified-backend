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
    /// Whether it gives wrong results on a big-endian machine.
    pub only_little_endian: bool,
}

/// The programs of a suite in the list.
pub fn programs(suite: &str) -> Vec<Program<'static>> {
    let groups = read(LIST).unwrap_or_else(|error| panic!("{error}"));
    let programs = groups.into_iter().flat_map(|group| group.programs);
    programs.filter(|program| program.suite == suite).collect()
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
            let (suite, name, only_little_endian) = match words[..] {
                [suite, name] => (suite, name, false),
                [suite, name, "little-endian"] => (suite, name, true),
                _ => return error("not a program"),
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
            group.programs.push(Program {
                suite,
                name,
                only_little_endian,
            });
        } else {
            let (arithmetic, name) = match line.split_once(": ") {
                Some(("integer", name)) => (Arithmetic::Integer, name),
                Some(("floating point", name)) => (Arithmetic::FloatingPoint, name),
                _ => return error("not a group"),
            };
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
    let list = "# a comment\n\ninteger: AES, twice\n  Embench a\n  TACLeBench a little-endian\n\
                \nfloating point: b\n  TACLeBench b\n";
    let program = |suite, name, only_little_endian| Program {
        suite,
        name,
        only_little_endian,
    };
    let expected = [
        Group {
            name: "AES, twice",
            arithmetic: Arithmetic::Integer,
            programs: vec![
                program("Embench", "a", false),
                program("TACLeBench", "a", true),
            ],
        },
        Group {
            name: "b",
            arithmetic: Arithmetic::FloatingPoint,
            programs: vec![program("TACLeBench", "b", false)],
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
