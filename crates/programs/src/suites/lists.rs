//! The lists of programs that cannot work on some ISA, or that need many instructions.
use std::collections::HashSet;

use isa_abi::Abi;
use isa_spec::machine::{Endianness, Machine};

use super::{LEVELS, USUAL_STEPS};

fn check(is_right: bool, problem: impl FnOnce() -> String) -> Result<(), String> {
    is_right.then_some(()).ok_or_else(problem)
}

/// Why a program does not count, and how it fails.
#[derive(Clone, Default)]
pub struct Excuse {
    pub why: String,
    /// The error must contain one of these. Otherwise the program fails for another
    /// reason, which may be a mistake of ours.
    pub errors: Vec<String>,
}

pub const LEFT_OUT: &str = "Left out";

/// A program that needs many instructions.
pub struct Large<'a> {
    pub name: &'a str,
    /// The most that it was seen to need, in millions.
    pub millions: u64,
    /// Where it takes turns in the short version.
    pub isas: Vec<String>,
}

impl Large<'_> {
    /// Whether the usual limit of the simulator is too low.
    pub fn needs_more(&self) -> bool {
        self.millions * 1_000_000 > USUAL_STEPS
    }
}

/// Reads a list of large programs. `tests/tacle-bench/large.txt` explains the format.
pub fn read_large<'a>(list: &'a str, isas: &[String]) -> Result<Vec<Large<'a>>, String> {
    let mut large = vec![];
    let mut turns = vec![];
    for line in list.lines().filter(|line| !line.starts_with('#')) {
        if line.starts_with(' ') {
            let has_turns = !turns.is_empty();
            check(has_turns, || {
                format!("a heading with ISAs comes first: {line}")
            })?;
            let mut words = line.split_whitespace();
            let name = words.next().unwrap();
            let millions = words.next().and_then(|number| number.parse().ok());
            let millions = millions.ok_or_else(|| format!("no number of instructions: {line}"))?;
            check(millions >= 100, || format!("not a large program: {line}"))?;
            large.push(Large {
                name,
                millions,
                isas: turns.clone(),
            });
        } else if let Some(names) = line.strip_prefix("turns on ") {
            turns = match names {
                "all ISAs" => isas.to_vec(),
                _ => names.split(' ').map(String::from).collect(),
            };
            let are_known = turns.iter().all(|name| isas.contains(name));
            check(are_known, || format!("unknown ISA in: {line}"))?;
        } else {
            check(line.is_empty(), || format!("not a heading: {line}"))?;
        }
    }
    Ok(large)
}

/// Programs that do not count, for one reason.
pub struct Group {
    /// The name of the list with the reason, and how the programs fail.
    pub excuse: Excuse,
    pub levels: Vec<&'static str>,
    /// Whether the compilation needs too much time or memory.
    pub slow: bool,
    pub programs: Vec<String>,
}

impl Group {
    fn has(&self, program: &str, level: &str) -> bool {
        self.levels.contains(&level) && self.programs.iter().any(|name| name == program)
    }
}

/// Reads a list called `kind`. `tests/gcc-torture/left-out.txt` explains the format.
/// Skips groups with a condition that is not true for the target.
fn read_groups(
    kind: &str,
    list: &str,
    applies: impl Fn(&str) -> Result<bool, String>,
    present: &[&str],
) -> Result<Vec<Group>, String> {
    let mut groups: Vec<Group> = vec![];
    let mut counts = vec![];
    let mut downloaded = true;
    let no_heading = |line| format!("a heading comes first: {line}");
    for line in list.lines().filter(|line| !line.starts_with('#')) {
        if line.starts_with(' ') {
            let group = groups.last_mut().ok_or_else(|| no_heading(line))?;
            let is_checked = !downloaded || !group.excuse.errors.is_empty();
            check(is_checked, || format!("no error is given for {line}"))?;
            for name in line.split_whitespace() {
                let is_right = present.contains(&name) == downloaded;
                check(is_right, || format!("{name} is there: {}", !downloaded))?;
                group.programs.push(name.to_owned());
            }
        } else if let Some(error) = line.strip_prefix("=> ") {
            let group = groups.last_mut().ok_or_else(|| no_heading(line))?;
            group.excuse.errors.push(error.to_owned());
        } else if !line.is_empty() {
            let conditions = line
                .strip_prefix('(')
                .and_then(|rest| rest.split_once(") "));
            let (conditions, reason) = conditions.unwrap_or(("", line));
            let conditions = conditions.split(", ").filter(|text| !text.is_empty());
            let (levels, others): (Vec<_>, Vec<_>) = conditions.partition(|c| c.starts_with('-'));
            let are_known = levels.iter().all(|level| LEVELS.contains(level));
            check(are_known, || format!("unknown level in: {line}"))?;
            let mut listed = LEVELS.to_vec();
            listed.retain(|level| levels.is_empty() || levels.contains(level));
            downloaded = !others.contains(&"not downloaded");
            let slow = others.contains(&"slow to compile");
            let mut all_apply = true;
            if downloaded {
                for condition in others {
                    all_apply &= applies(condition)?;
                }
            }
            counts.push(all_apply);
            groups.push(Group {
                excuse: Excuse {
                    why: format!("{kind}: {reason}"),
                    errors: vec![],
                },
                levels: listed,
                slow,
                programs: vec![],
            });
        }
    }
    let mut counts = counts.into_iter();
    groups.retain(|_| counts.next().unwrap());
    Ok(groups)
}

/// Checks that at most one group has a program at each level. Another one would have no
/// effect, so nothing would notice if it is wrong.
fn check_listed_once(groups: &[Group]) -> Result<(), String> {
    let mut listed = HashSet::new();
    for group in groups {
        for (program, level) in group
            .programs
            .iter()
            .flat_map(|p| group.levels.iter().map(move |l| (p, l)))
        {
            let is_new = listed.insert((program, level));
            check(is_new, || format!("{program} is listed twice at {level}"))?;
        }
    }
    Ok(())
}

/// What the conditions in the lists ask about.
#[derive(Clone, Copy)]
pub struct Target<'a> {
    pub isa: &'a str,
    /// The names of all known ISAs, so that a wrong name in a list is an error.
    pub isas: &'a [String],
    pub machine: &'a Machine,
    pub abi: &'a Abi,
}

/// Reads the lists of programs that do not count on an ISA. Each list has a name.
pub fn read_lists(
    target: &Target,
    lists: &[(&str, &str)],
    present: &[&str],
) -> Result<Vec<Group>, String> {
    let Target {
        isa,
        isas,
        machine,
        abi,
    } = *target;
    let call = &abi.call;
    let by_reference = call.by_reference_above.is_some()
        || call.aggregates_by_reference
        || call.spilled_aggregates_by_reference;
    let applies = |condition: &str| {
        Ok(match condition {
            "big-endian" => machine.data_endianness == Endianness::Big,
            "128-bit long double" => abi.data.long_double.size == 16,
            "structures passed directly" => !by_reference,
            "structures passed by reference" => by_reference,
            "vectors passed directly" => call.by_reference_above.is_none(),
            "stack aligned to less than 16 bytes" => abi.stack_alignment < 16,
            "slow to compile" => true,
            name if isas.iter().any(|known| known == name) => name == isa,
            _ => return Err(format!("unknown condition {condition}")),
        })
    };
    let mut groups = vec![];
    for (name, list) in lists {
        groups.extend(read_groups(name, list, applies, present)?);
    }
    check_listed_once(&groups)?;
    Ok(groups)
}

pub fn group_of<'a>(groups: &'a [Group], program: &str, level: &str) -> Option<&'a Group> {
    groups.iter().find(|group| group.has(program, level))
}

/// Why a program does not count, if a list has it.
pub fn excuse_of(groups: &[Group], program: &str, level: &str) -> Option<Excuse> {
    group_of(groups, program, level).map(|group| group.excuse.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn isa_names() -> Vec<String> {
        ["or1k", "rv32im", "toymin"].map(String::from).to_vec()
    }

    #[test]
    fn large_programs_need_known_isas() {
        let found = read_large("turns on or1k z80\n  one 100 million\n", &isa_names());
        assert_eq!(found.err().unwrap(), "unknown ISA in: turns on or1k z80");
    }

    #[test]
    fn small_programs_are_not_large() {
        let found = read_large("turns on or1k\n  one 99 million\n", &isa_names());
        assert_eq!(
            found.err().unwrap(),
            "not a large program:   one 99 million"
        );
    }

    #[test]
    fn large_programs_need_a_number() {
        let found = read_large("turns on or1k\n  one\n", &isa_names());
        assert_eq!(found.err().unwrap(), "no number of instructions:   one");
    }

    #[test]
    fn lists_are_read() {
        let list = "# a comment\n\nA reason: a (b)\n=> x: y\n=> z\n  one two\n  three\n\n\
                    (yes, -O1, -Os) Another\n=> x\n  one\n\n(no) A third\n=> x\n  four\n\n\
                    (slow to compile, yes, -O2) Slow\n=> x\n  five\n\n\
                    (not downloaded) A fourth\n  six\n";
        let present = ["one", "two", "three", "four", "five"];
        let groups = read_groups("Left out", list, |c| Ok(c != "no"), &present).unwrap();
        let found = groups.iter().map(|group| {
            (
                &*group.excuse.why,
                group.levels.join(" "),
                group.programs.join(" "),
            )
        });
        let expected = [
            (
                "Left out: A reason: a (b)",
                "-O0 -O1 -O2 -Os",
                "one two three",
            ),
            ("Left out: Another", "-O1 -Os", "one"),
            ("Left out: Slow", "-O2", "five"),
            ("Left out: A fourth", "-O0 -O1 -O2 -Os", "six"),
        ];
        let expected =
            expected.map(|(why, levels, names)| (why, levels.to_owned(), names.to_owned()));
        assert_eq!(found.collect::<Vec<_>>(), expected);
        assert!(groups[1].has("one", "-O1") && !groups[1].has("one", "-O2"));
        assert!(!groups[1].has("two", "-O1"));
        assert_eq!(groups[0].excuse.errors, ["x: y", "z"]);
        let slow: Vec<_> = groups.iter().map(|group| group.slow).collect();
        assert_eq!(slow, [false, false, true, false]);
    }

    #[test]
    fn second_entries_are_noticed() {
        let list =
            "(-O0, -O1) A\n=> x\n  one\n\n(-O2) B\n=> x\n  one\n\n(-O1, -Os) C\n=> x\n  one\n";
        let found =
            check_listed_once(&read_groups("Left out", list, |_| Ok(true), &["one"]).unwrap());
        assert_eq!(found.err().unwrap(), "one is listed twice at -O1");
    }

    #[test]
    fn unknown_programs_are_errors() {
        let found = read_groups(
            "Left out",
            "A reason\n=> x\n  six\n",
            |_| Ok(true),
            &["one"],
        );
        assert_eq!(found.err().unwrap(), "six is there: false");
    }

    #[test]
    fn errors_are_needed() {
        let found = read_groups("Left out", "A reason\n  one\n", |_| Ok(true), &["one"]);
        assert_eq!(found.err().unwrap(), "no error is given for   one");
    }

    #[test]
    fn downloaded_programs_are_noticed() {
        let found = read_groups(
            "Left out",
            "(not downloaded) A\n  one\n",
            |_| Ok(true),
            &["one"],
        );
        assert_eq!(found.err().unwrap(), "one is there: true");
    }
}
