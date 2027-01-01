//! Programs by their names, built and checked as the tests of a finished compiler do it.
use super::{LEVELS, Program};
use crate::{
    Tools, in_parallel,
    suites::{
        self, Suite, limits,
        lists::{Group, Large, Target, group_of, read_large, read_lists},
    },
};

/// The answer about one name.
#[derive(Clone, Debug)]
pub enum Named {
    Program(Program),
    /// It cannot work on this ISA at one of the [`LEVELS`], with the reason. The caller
    /// decides what that means for the group, and for the report.
    LeftOut(String),
}

/// The programs with these names, in the same order. Each name is a suite and a program, as
/// in `tests/benchmark.txt`, or `C` and a program in `tests/c`.
///
/// Compiles and runs those that must print the same as on this machine. `tools` is only for
/// the files of that. They stay in its folder, and their names have those of the programs.
/// Two calls at the same time need two folders, otherwise they disturb each other.
///
/// A name that nothing has is an error. **There is on purpose no way to get all programs:** a
/// caller that does not know which ones are visible must not measure any, because half of
/// the benchmark is hidden. Only `vb hidden-half` names the hidden ones, and it shows nothing
/// about a single one.
pub fn named(names: &[(&str, &str)], target: &Target, tools: &Tools) -> Result<Vec<Named>, String> {
    let mut known: Vec<Known> = vec![];
    for (suite, _) in names {
        if !known.iter().any(|known| known.suite == *suite) {
            let suite = Suite::named(suite)?;
            let programs = suite.programs()?;
            let (left_out, large) = (suite.left_out(), suite.large());
            known.push(Known::new(suite.name(), programs, left_out, large, target)?);
        }
    }
    let numbered: Vec<_> = names.iter().enumerate().collect();
    let found = in_parallel(&numbered, |(number, (suite, name))| {
        let mut known = known.iter();
        let known = known.find(|known| known.suite == *suite);
        known
            .expect("it was read above")
            .get(name, *number, target, tools)
    });
    found.into_iter().collect()
}

/// What is known about the programs of a suite.
struct Known {
    suite: &'static str,
    programs: Vec<suites::Program>,
    left_out: Vec<Group>,
    large: Vec<Large<'static>>,
}

impl Known {
    fn new(
        suite: &'static str,
        programs: Vec<suites::Program>,
        left_out: &[(&str, &str)],
        large: &'static str,
        target: &Target,
    ) -> Result<Self, String> {
        let names: Vec<_> = programs.iter().map(|program| &*program.name).collect();
        Ok(Self {
            suite,
            left_out: read_lists(target, left_out, &names)?,
            large: read_large(large, target.isas)?,
            programs,
        })
    }

    /// `number` keeps the files apart if the caller gives a name twice.
    fn get(
        &self,
        name: &str,
        number: usize,
        target: &Target,
        tools: &Tools,
    ) -> Result<Named, String> {
        let suite = self.suite;
        let mut programs = self.programs.iter();
        let program = programs.find(|program| program.name == name);
        let program = program.ok_or_else(|| format!("{suite} has no program {name}"))?;
        for level in LEVELS {
            if let Some(group) = group_of(&self.left_out, name, level) {
                let (isa, why) = (target.isa, &group.excuse.why);
                let text = format!("{suite} {name} cannot work on {isa} at {level}. {why}");
                return Ok(Named::LeftOut(text));
            }
        }
        // Otherwise, a rule that changes the output could look good.
        let expected = program.expected(tools, &format!("{number}-{suite}-"));
        let expected = expected.ok_or("nothing says what a program should print");
        let is_large = self.large.iter().any(|l| l.name == name && l.needs_more());
        let texts = |options: &[&str]| options.iter().map(|option| option.to_string()).collect();
        Ok(Named::Program(Program {
            name: name.to_owned(),
            files: program.files.clone(),
            clang: texts(&program.clang()),
            linker: texts(program.linker),
            expected: expected.map_err(|error| format!("{suite} {name}: {error}"))?,
            // Without simulated interrupts (Q381).
            options: limits(is_large),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::suites::{LARGE, Prints};

    const LEFT_OUT: &str = "\
        (big-endian, -Os) A reason\n=> x\n  small\n\n\
        (or1k, -O0) Only where nothing is measured\n=> x\n  plain\n";
    const HUGE: &str = "turns on all ISAs\n  plain 100 million\n  huge 900 million\n";

    /// Invented programs, and the lists of a suite.
    #[test]
    fn the_lists_and_the_limits_are_those_of_the_tests() {
        let program = |name: &str, prints| suites::Program {
            name: name.to_owned(),
            files: vec!["a.c".into(), "b.c".into()],
            options: vec!["-Dx".to_owned()],
            target_options: &["-w"],
            linker: &["--option"],
            prints,
        };
        let programs = vec![
            program("small", Prints::Nothing),
            program("plain", Prints::Nothing),
            program("huge", Prints::Nothing),
            program("unknown-output", Prints::Anything),
        ];
        let isas = ["or1k", "rv32im"].map(String::from);
        let (big, little) = (isa_or1k(), isa_riscv::machine());
        let abi = isa_riscv::abi::ilp32();
        // Nothing is compiled or written.
        let tools = Tools::new("".into(), String::new(), env!("CARGO_MANIFEST_DIR").into());
        let tools = tools.unwrap();
        for (isa, machine) in [("or1k", &big), ("rv32im", &little)] {
            let target = Target {
                isa,
                isas: &isas,
                machine,
                abi: &abi,
            };
            let lists = [("Left out", LEFT_OUT)];
            let known = Known::new("Suite", programs.clone(), &lists, HUGE, &target).unwrap();
            let get = |name| known.get(name, 0, &target, &tools);
            match (isa, get("small").unwrap()) {
                ("or1k", Named::LeftOut(why)) => assert_eq!(
                    why,
                    "Suite small cannot work on or1k at -Os. Left out: A reason"
                ),
                ("rv32im", Named::Program(_)) => {}
                (_, other) => panic!("{other:?}"),
            }
            for (name, limits) in [("plain", limits(false)), ("huge", LARGE)] {
                let Named::Program(program) = get(name).unwrap() else {
                    panic!("{name}")
                };
                assert_eq!(format!("{:?}", program.options), format!("{limits:?}"));
                assert!(!program.options.has_interrupts);
                assert_eq!(program.clang, ["-w", "-Dx"]);
                assert_eq!(program.linker, ["--option"]);
                assert_eq!(program.files.len(), 2);
                assert_eq!(program.expected, Ok(vec![]));
            }
            assert_eq!(
                get("unknown-output").unwrap_err(),
                "Suite unknown-output: nothing says what a program should print"
            );
            // It names no other program.
            assert_eq!(get("smal").unwrap_err(), "Suite has no program smal");
        }
    }

    /// Only big-endian.
    fn isa_or1k() -> isa_spec::machine::Machine {
        isa_spec::machine::Machine {
            data_endianness: isa_spec::machine::Endianness::Big,
            ..isa_riscv::machine()
        }
    }
}
