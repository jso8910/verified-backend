//! The list of benchmark programs, `tests/benchmark.txt`.
use std::collections::HashSet;

pub use programs::Arithmetic;

use crate::names::Text;

pub const LIST: &str = include_str!("../../../tests/benchmark.txt");

/// A program with fewer instructions on any ISA does not count.
const TOO_SHORT: u64 = 10_000;
/// A program with more instructions on any ISA waits for a faster simulator.
const TOO_LONG: u64 = 200_000_000;

const SUITES: [&str; 3] = ["Embench", "TACLeBench", "DeviceLibraries"];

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
/// The spelling does not matter: `CRC32_loop`, `crc 32` and `aha mont64` count too. A name
/// inside a longer word does not count, such as the one in "covered".
pub fn names_program(text: &str) -> Result<bool, String> {
    let text = Text::new(text);
    let groups = read(LIST)?;
    let mut programs = groups.iter().flat_map(|group| &group.programs);
    Ok(programs.any(|program| text.has_words(program.suite) || text.has_words(program.name)))
}

/// The programs of a suite in `list`, sorted.
fn programs<'a>(list: &'a str, suite: &str) -> Result<Vec<&'a str>, String> {
    let groups = read(list)?;
    let programs = groups.into_iter().flat_map(|group| group.programs);
    let programs = programs.filter(|program| program.suite == suite);
    let mut names: Vec<_> = programs.map(|program| program.name).collect();
    names.sort();
    Ok(names)
}

/// Checks that `list` has exactly the programs of a suite that were downloaded. This is about both
/// halves, so the error does not say which programs are hidden.
pub fn check_programs(list: &str, suite: &str, present: &[&str]) -> Result<(), String> {
    let mut present = present.to_vec();
    present.sort();
    let listed = programs(list, suite)?;
    if listed == present {
        return Ok(());
    }
    Err(format!(
        "the list of the benchmark has other programs of {suite}: {listed:?} instead of {present:?}"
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
            // Two suites have a `statemate`.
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

/// Two groups of similar length. One of them gets hidden.
pub type Pair<'a> = [&'a str; 2];

/// The pairs that a list gives. They are no secret.
pub fn pairs<'a>(groups: &[Group<'a>]) -> Result<Vec<Pair<'a>>, String> {
    // Integer, floating point, and the groups that have only programs that wait.
    let mut kinds = [vec![], vec![], vec![]];
    for group in groups {
        let counted = group.programs.iter().map(|program| program.instructions);
        let counted: Vec<_> = counted.filter(|i| i.smallest >= TOO_SHORT).collect();
        if counted.is_empty() {
            continue;
        }
        let logarithms = counted.iter().map(|i| (i.mean as f64).ln());
        let length = logarithms.sum::<f64>() / counted.len() as f64;
        let kind = match group.arithmetic {
            _ if counted.iter().all(|i| i.largest > TOO_LONG) => 2,
            Arithmetic::Integer => 0,
            Arithmetic::FloatingPoint => 1,
        };
        kinds[kind].push((length, group.name));
    }
    let mut pairs = vec![];
    let mut left_over = vec![];
    for mut kind in kinds {
        kind.sort_by(|(a, first), (b, second)| a.total_cmp(b).then(first.cmp(second)));
        let (neighbours, longest) = kind.as_chunks::<2>();
        pairs.extend(neighbours.iter().map(|pair| pair.map(|(_, name)| name)));
        left_over.extend(longest.iter().map(|(_, name)| *name));
    }
    match left_over[..] {
        [] => {}
        [first, second] => pairs.push([first, second]),
        _ => return Err(format!("{} groups have no neighbour", left_over.len())),
    }
    Ok(pairs)
}

/// The programs that can be measured of the groups in `names`, which has the visible half of
/// the benchmark: one name of a group in each line, and comments with `#`. `list` has all
/// groups. Programs that are too short or too long are left out, and so are groups that have no
/// others.
///
/// **No error has a name or a line of the file,** only numbers (Q451). The missing groups are the
/// hidden ones, and nobody knows what a wrong file has.
pub fn visible<'a>(list: &'a str, names: &str) -> Result<Vec<Group<'a>>, String> {
    half(list, names, true)
}

/// The same for **the hidden groups:** the other one of each pair. Only `vb hidden-half` may call
/// this. Nobody may see the result, or anything about a single group or program in it.
pub fn hidden<'a>(list: &'a str, names: &str) -> Result<Vec<Group<'a>>, String> {
    half(list, names, false)
}

fn half<'a>(list: &'a str, names: &str, is_visible: bool) -> Result<Vec<Group<'a>>, String> {
    let mut groups = read(list)?;
    let pairs = pairs(&groups)?;
    let lines = (1..).zip(names.lines().map(str::trim_end));
    let lines = lines.filter(|(_, line)| !line.is_empty() && !line.starts_with('#'));
    let mut chosen = HashSet::new();
    for (number, line) in lines {
        if !pairs.iter().flatten().any(|name| *name == line) {
            return Err(format!(
                "line {number} is not the name of a group of the benchmark that counts"
            ));
        }
        if !chosen.insert(line) {
            return Err(format!("line {number} has a group again"));
        }
    }
    let is_chosen = |name: &&&str| chosen.contains(**name);
    let wrong = pairs.iter();
    let wrong = wrong.filter(|pair| pair.iter().filter(is_chosen).count() != 1);
    match wrong.count() {
        0 => {}
        wrong => {
            return Err(format!(
                "one group of each pair is visible, but this is not so for {wrong} of {} pairs",
                pairs.len()
            ));
        }
    }
    groups.retain_mut(|group| {
        group
            .programs
            .retain(|program| why_not_measured(program).is_none());
        let is_counted = pairs.iter().flatten().any(|name| *name == group.name);
        let is_chosen = is_counted && chosen.contains(group.name) == is_visible;
        is_chosen && !group.programs.is_empty()
    });
    Ok(groups)
}

/// The programs of the groups in `names` that [`visible`] leaves out, with the reason. This is
/// only about visible groups too.
pub fn not_measured<'a>(list: &'a str, names: &str) -> Result<Vec<String>, String> {
    // It checks `names`, so nothing below can be about a hidden group.
    visible(list, names)?;
    let mut groups = read(list)?;
    groups.retain(|group| names.lines().any(|line| line.trim_end() == group.name));
    let programs = groups.iter().flat_map(|group| &group.programs);
    let why = |program: &Program| {
        let reason = why_not_measured(program)?;
        Some(format!("{} {}: {reason}", program.suite, program.name))
    };
    Ok(programs.filter_map(why).collect())
}

fn why_not_measured(program: &Program) -> Option<&'static str> {
    match program.instructions {
        i if i.smallest < TOO_SHORT => Some("too few instructions on one of the ISAs"),
        i if i.largest > TOO_LONG => Some("too long for the simulator on one of the ISAs"),
        _ => None,
    }
}

#[test]
fn only_the_visible_groups_are_measured() {
    let list = "\
        integer: a\n  Embench a 10000 20000 15000\n  Embench short 9999 20000 15000\n  \
        Embench long 10000 200000001 15000\n\
        integer: b, too\n  TACLeBench b 10000 200000000 16000\n\
        integer: c\n  Embench c 10000 200000001 15000\n\
        floating point: d\n  Embench d 10000 200000001 15000\n\
        integer: tiny\n  Embench tiny 1 2 1\n";
    let found_by = |half: fn(&'static str, &str) -> _, names: &str| {
        let groups: Vec<Group> = half(list, names)?;
        let names = groups.iter().map(|group| {
            let programs = group.programs.iter().map(|program| program.name);
            (group.name, programs.collect::<Vec<_>>())
        });
        Ok::<_, String>(names.collect::<Vec<_>>())
    };
    let found = |names: &str| found_by(visible, names);
    let other = |names: &str| found_by(hidden, names);
    assert_eq!(other("d\na\n"), Ok(vec![("b, too", vec!["b"])]));
    assert_eq!(other("b, too\nd\n"), Ok(vec![("a", vec!["a"])]));
    assert_eq!(other("a\n"), found("a\n"));
    assert!(other("a\n").is_err());
    assert_eq!(found("# x\n\nd\na\n"), Ok(vec![("a", vec!["a"])]));
    assert_eq!(found("b, too\nc\n"), Ok(vec![("b, too", vec!["b"])]));
    let long = |name| format!("Embench {name}: too long for the simulator on one of the ISAs");
    let short = "Embench short: too few instructions on one of the ISAs".to_owned();
    let left_out = |names: &str| not_measured(list, names);
    assert_eq!(left_out("a\nd\n"), Ok(vec![short, long("long"), long("d")]));
    assert_eq!(left_out("b, too\nc\n"), Ok(vec![long("c")]));
    assert!(left_out("a\n").is_err());
    let pairs = |wrong| {
        let text = "one group of each pair is visible, but this is not so for";
        Err(format!("{text} {wrong} of 2 pairs"))
    };
    // Missing groups, and a list that has both halves.
    assert_eq!(found(""), pairs(2));
    assert_eq!(found("a\n"), pairs(1));
    assert_eq!(found("a\nb, too\nc\n"), pairs(1));
    assert_eq!(found("a\nb, too\nc\nd\n"), pairs(2));
    assert_eq!(found("a\nc\na\n"), Err("line 3 has a group again".into()));
    for wrong in ["e", "tiny", "Embench a", " a"] {
        let error = "line 4 is not the name of a group of the benchmark that counts";
        assert_eq!(found(&format!("a\n\nc\n{wrong}\n")), Err(error.into()));
    }
}

/// Two programs of a group can have the same name, but only in different suites.
#[test]
fn a_program_is_known_by_its_suite_and_name() {
    let is_right = read(LIST).unwrap().iter().all(|group| {
        let programs = group.programs.iter();
        let names: HashSet<_> = programs
            .map(|program| (program.suite, program.name))
            .collect();
        names.len() == group.programs.len()
    });
    assert!(is_right);
}

#[test]
fn the_list_is_right() {
    let groups = read(LIST).unwrap();
    let count = |suite| programs(LIST, suite).unwrap().len();
    assert_eq!(SUITES.map(count), [19, 55, 10]);
    assert_eq!(groups.len(), 52);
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
    let expected = "b0dbfaaa699dcbc109dedac7d1ca5553df993138fb395d5c878cf34703ae7050";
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
#[should_panic(expected = "the list of the benchmark has other programs of TACLeBench")]
fn other_names_are_noticed() {
    let mut present = programs(LIST, "TACLeBench").unwrap();
    let mpeg2 = present.iter_mut().find(|name| **name == "mpeg2");
    *mpeg2.unwrap() = "mpeg3";
    check_programs(LIST, "TACLeBench", &present).unwrap();
}
