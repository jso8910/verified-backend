//! Programs by name, with those of `tests/c`: they are not in the benchmark. The tests of the
//! machine-code layer build all others with the same code.
use std::path::Path;

use isa_riscv::{abi::ilp32, machine};
use programs::{
    FAR_CALLS, PROGRAMS, Tools,
    measure::{Named, named},
    suites::{Suite, lists::Target},
};

/// Each test needs its own folder. Otherwise, one could run a file that another is writing.
fn of(folder: &str, names: &[(&str, &str)]) -> Result<Vec<Named>, String> {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("named")
        .join(folder);
    let tools = Tools::new("/nonexistent".into(), "none".to_owned(), folder).unwrap();
    let isas = ["rv32im".to_owned()];
    let target = Target {
        isa: "rv32im",
        isas: &isas,
        machine: &machine(),
        abi: &ilp32(),
    };
    named(names, &target, &tools)
}

#[test]
fn only_the_named_programs_are_there() {
    // Not in the order of the folder, and one of them twice.
    let found = of(
        "found",
        &[
            ("C", "sort"),
            ("C", "long_branch"),
            ("C", "crc32"),
            ("C", "sort"),
        ],
    )
    .unwrap();
    let found = found.into_iter().map(|named| match named {
        Named::Program(program) => program,
        Named::LeftOut(why) => panic!("{why}"),
    });
    let found: Vec<_> = found.collect();
    let names: Vec<_> = found.iter().map(|program| &*program.name).collect();
    assert_eq!(names, ["sort", "long_branch", "crc32", "sort"]);
    for program in &found {
        let file = Path::new(PROGRAMS).join(format!("{}.c", program.name));
        assert_eq!(program.files, [file]);
        // What this machine prints.
        assert!(!program.expected.as_ref().unwrap().is_empty());
        let far: &[&str] = match &*program.name {
            "long_branch" => &FAR_CALLS,
            _ => &[],
        };
        assert_eq!(program.clang, far);
    }
    assert_eq!(of("found", &[]).unwrap().len(), 0);
}

#[test]
fn unknown_names_are_errors() {
    for (name, error) in [
        (("C", "crc"), "C has no program crc"),
        (("C", ""), "C has no program "),
        // It is a part of all others.
        (("C", "runtime"), "C has no program runtime"),
        (("Invented", "sort"), "there is no suite Invented"),
        (("c", "sort"), "there is no suite c"),
    ] {
        assert_eq!(of("unknown", &[("C", "sort"), name]).unwrap_err(), error);
    }
}

#[test]
fn suites_have_names() {
    let suites = [
        Suite::C,
        Suite::Embench,
        Suite::TacleBench,
        Suite::DeviceLibraries,
    ];
    for suite in suites {
        assert_eq!(Suite::named(suite.name()), Ok(suite));
    }
}
