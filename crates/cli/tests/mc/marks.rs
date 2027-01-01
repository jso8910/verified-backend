//! The marks that say which rule wrote each instruction must be right, and must not change the
//! code. The compiler itself stops if an instruction that only rules write has none.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

use ::rules::{Node, Rule, operation::Operation};
use model::TargetModel;
use programs::{
    Output, in_parallel,
    measure::{LEVELS, Mark, Purpose, Time, loads_the_same, marks},
    options_of, programs, stem,
};
use sim::Options;

use crate::{
    rules, test_rules,
    tools::{ElfFile, Tools, decode},
};

fn option(model: &TargetModel) -> String {
    format!("-{}-test-rule-marks", model.names.triple)
}

/// The rules of the compiler by their names.
struct Names(BTreeMap<String, Rule>);

/// What the marks of a file say.
#[derive(Default)]
struct Seen {
    purposes: BTreeSet<Purpose>,
    /// How many instructions in delay slots have a mark.
    in_slots: usize,
}

impl Names {
    fn new(isa: &str, model: &TargetModel) -> Self {
        let set = match rules::has_test_rules(isa) {
            true => test_rules::all_rules(model).0,
            false => rules::read(isa, model),
        };
        let names = set.rules.into_iter().map(|rule| (rule.name.clone(), rule));
        Self(names.collect())
    }

    /// Each mark of a file must be at an instruction that its rule has.
    fn check(&self, model: &TargetModel, file: &Path, marks: &BTreeMap<u32, Mark>) -> Seen {
        let elf = ElfFile::read(file).unwrap();
        let mut seen = Seen::default();
        for (&address, mark) in marks {
            let place = || format!("{}, {address:#x}: {mark}", file.display());
            let rule = self.0.get(&mark.rule);
            let rule = rule.unwrap_or_else(|| panic!("{}: no such rule", place()));
            let start = (address - elf.text_address) as usize;
            let (found, _) = decode(model, &elf.text[start..])
                .unwrap_or_else(|| panic!("{}: no instruction", place()));
            assert!(
                rule.steps().iter().any(|step| step.form == found.form),
                "{}: the rule has no such instruction",
                place()
            );
            seen.purposes.extend(&mark.purposes);
            seen.in_slots += usize::from(is_in_slot(model, &elf.text[..start]));
        }
        assert!(!marks.is_empty(), "{} has no marks", file.display());
        seen
    }
}

/// Whether the code ends with an instruction that has delay slots.
fn is_in_slot(model: &TargetModel, before: &[u8]) -> bool {
    model.instructions.iter().enumerate().any(|(form, known)| {
        let start = before.len().checked_sub(known.size.into());
        known.delay_slots > 0
            && start.is_some_and(|start| {
                decode(model, &before[start..]).is_some_and(|(found, _)| found.form == form)
            })
    })
}

/// The linked program of a C file, for the normal compiler and with marks.
fn both(
    model: &TargetModel,
    tools: &Tools,
    name: &str,
    file: &Path,
    options: &[&str],
    libraries: &[Vec<PathBuf>; 2],
) -> [PathBuf; 2] {
    let options = [options, options_of(file)].concat();
    let mark = option(model);
    let marked = [&options[..], &["-mllvm", &mark]].concat();
    [
        ("", &options, &libraries[0]),
        ("-marked", &marked, &libraries[1]),
    ]
    .map(|(end, options, library)| {
        let name = format!("marks-{name}{end}");
        let object =
            programs::compile_file(tools, &format!("{name}-"), file, Output::Object, options);
        let (object, _) = object.unwrap_or_else(|error| panic!("{name}: {error}"));
        let program = programs::link(tools, &name, &[object], library, &[]);
        program.unwrap_or_else(|error| panic!("{name}: {error}"))
    })
}

fn library(tools: &Tools, prefix: &str, options: &[&str]) -> Vec<PathBuf> {
    let options = [&["-O2"], options].concat();
    let compile = |file: &Path| {
        let object = programs::compile_file(tools, prefix, file, Output::Object, &options)?;
        Ok(object.0)
    };
    programs::library(&crate::run::llvm(), compile).unwrap()
}

/// All programs of `tests/c`, with the library, at the levels that are measured.
pub fn check(isa: &str, model: &TargetModel, tools: &Tools) {
    let names = Names::new(isa, model);
    let mark = option(model);
    let libraries = [
        library(tools, "marks-library-", &[]),
        library(tools, "marks-library-marked-", &["-mllvm", &mark]),
    ];
    let far = format!("-{}-test-reach=256", model.names.triple);
    let mut cases = vec![];
    for file in programs().unwrap() {
        for level in LEVELS {
            cases.push((file.clone(), format!("{}{level}", stem(&file)), vec![level]));
        }
        if stem(&file) == "sha256" {
            let options = vec!["-O2", "-mllvm", &far];
            cases.push((file, "sha256-far".into(), options));
        }
    }
    let seen = in_parallel(&cases, |(file, name, options)| {
        let programs = both(model, tools, name, file, options, &libraries);
        let [normal, marked] = programs.each_ref().map(|file| fs::read(file).unwrap());
        let is_same = loads_the_same(&normal, &marked).unwrap();
        assert!(is_same, "{name}: the marks change the program");
        assert!(
            marks(&normal).unwrap().is_empty(),
            "{name}: marks without the option"
        );

        let seen = names.check(model, &programs[1], &marks(&marked).unwrap());
        // Also finds a mark that is not at the start of an instruction.
        let program = tools.simulator.load(&marked).unwrap();
        let options = Options {
            records_executed: true,
            ..programs::suites::limits(false)
        };
        let exit = program.run_with(options).unwrap();
        let time = Time::of(&program, &marked, &exit).unwrap();
        let with_rule: u64 = time.rules().values().sum();
        assert!(with_rule > 0 && time.unmarked > 0, "{name}");
        assert_eq!(with_rule + time.unmarked, time.cycles, "{name}");
        seen
    });
    let far = cases.iter().position(|(_, name, _)| name == "sha256-far");
    let far = &seen[far.unwrap()].purposes;
    assert!(far.contains(&Purpose::LongJump), "{far:?}");
    let all: BTreeSet<_> = seen
        .iter()
        .flat_map(|seen| &seen.purposes)
        .copied()
        .collect();
    println!("purposes: {all:?}");
    for purpose in [
        Purpose::Copy,
        Purpose::Spill,
        Purpose::SavedRegister,
        Purpose::StackPointer,
    ] {
        assert!(all.contains(&purpose), "no {purpose:?}: {all:?}");
    }
    let in_slots: usize = seen.iter().map(|seen| seen.in_slots).sum();
    println!("marks in delay slots: {in_slots}");
    let has_slots = model.instructions.iter().any(|form| form.delay_slots > 0);
    assert_eq!(in_slots > 0, has_slots);
}

/// The program's own accesses to its stack variables have no purpose, and those that LLVM adds
/// in the same function have one.
pub fn check_own_accesses(isa: &str, model: &TargetModel, tools: &Tools) {
    // More values than any of our ISAs has registers, all in use at the same time.
    let values = 0..40;
    let loads: String = values
        .clone()
        .map(|i| format!("  %v{i} = load volatile i32, ptr %from\n"))
        .collect();
    let sums: String = values
        .map(|i| format!("  %s{} = xor i32 %s{i}, %v{i}\n", i + 1))
        .collect();
    let ir = format!(
        "define i32 @f(i32 %s0, ptr %from) {{\n  %own = alloca i32\n{loads}\
         \x20 store volatile i32 %s0, ptr %own\n{sums}  ret i32 %s40\n}}\n"
    );
    let file = tools.write("marks-own.ll", &ir);
    let object = tools.path("marks-own.o");
    let output = ["-filetype=obj", "-o", object.to_str().unwrap()];
    let mark = option(model);
    let options = [&["-O2", &mark], &output[..]].concat();
    tools.llc(&options, &file).succeeded();

    let names = Names::new(isa, model);
    let marks = marks(&fs::read(&object).unwrap()).unwrap();
    names.check(model, &object, &marks);
    let mut stores: BTreeMap<_, Vec<&Mark>> = BTreeMap::new();
    for mark in marks.values() {
        let pattern = &names.0[&mark.rule].pattern;
        if matches!(pattern, Node::Operation(Operation::Store(_), _)) {
            stores.entry(&mark.purposes).or_default().push(mark);
        }
    }
    let own = stores.remove(&BTreeSet::new()).expect("the own store");
    // Each instruction of the rule has the mark.
    let steps = names.0[&own[0].rule].steps().len();
    assert_eq!(own.len(), steps, "{own:?}");
    for purpose in [Purpose::Spill, Purpose::SavedRegister] {
        let only = BTreeSet::from([purpose]);
        assert!(stores.remove(&only).is_some(), "no {purpose:?}");
    }
    assert!(stores.is_empty(), "{stores:?}");
}
