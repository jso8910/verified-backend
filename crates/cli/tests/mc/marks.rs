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
    measure::{LEVELS, Mark, Purpose, Time, loads_the_same, marks, uses},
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
    let mut cases = vec![];
    for file in programs().unwrap() {
        for level in LEVELS {
            cases.push((file.clone(), format!("{}{level}", stem(&file)), vec![level]));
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
        assert!(
            uses(&normal).unwrap().is_empty(),
            "{name}: numbers of uses without the option"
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
        let mut used = time.uses.keys();
        let other = used.find(|rule| !names.0.contains_key(*rule));
        assert!(
            !time.uses.is_empty() && other.is_none(),
            "{name}: {other:?}"
        );
        seen
    });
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
    // Other ISAs need such copies only if they have instructions that overwrite an operand.
    assert!(isa != "toyshort" || all.contains(&Purpose::TiedCopy));
    let in_slots: usize = seen.iter().map(|seen| seen.in_slots).sum();
    println!("marks in delay slots: {in_slots}");
    let has_slots = model.instructions.iter().any(|form| form.delay_slots > 0);
    assert_eq!(in_slots > 0, has_slots);
}

/// Compiles LLVM IR with marks and links it, because before that, an instruction with an address
/// can be one that does not exist.
fn linked(
    model: &TargetModel,
    tools: &Tools,
    name: &str,
    ir: &str,
    options: &[&str],
    for_the_linker: &[&str],
) -> PathBuf {
    let file = tools.write(&format!("marks-{name}.ll"), ir);
    let object = tools.path(&format!("marks-{name}.o"));
    let output = ["-filetype=obj", "-o", object.to_str().unwrap()];
    let mark = option(model);
    let options = [&["-O2", &mark], options, &output[..]].concat();
    tools.llc(&options, &file).succeeded();
    let options = [&["-e", "f"], for_the_linker].concat();
    let program = programs::link(tools, &format!("marks-{name}"), &[object], &[], &options);
    program.unwrap_or_else(|error| panic!("{name}: {error}"))
}

/// The marks of a function, which must have one at every instruction that is not a jump, a call,
/// a return or a `nop`. With `has_words`, there can be words between the instructions, and only
/// the compiler itself checks this.
fn marks_of(
    names: &Names,
    model: &TargetModel,
    tools: &Tools,
    name: &str,
    ir: &str,
    options: &[&str],
    has_words: bool,
) -> Vec<Mark> {
    let program = linked(model, tools, name, ir, options, &[]);
    let marks = marks(&fs::read(&program).unwrap()).unwrap();
    names.check(model, &program, &marks);

    let idioms = &model.idioms;
    let steps = [
        &idioms.nop,
        &idioms.jump,
        &idioms.jump_register,
        &idioms.ret,
    ];
    let calls = idioms
        .call
        .iter()
        .chain(idioms.call_register.iter().flatten());
    let without: BTreeSet<_> = steps
        .into_iter()
        .chain(calls)
        .map(|step| step.form)
        .collect();
    let elf = ElfFile::read(&program).unwrap();
    let mut start = 0;
    while !has_words && start < elf.text.len() {
        let (found, size) = decode(model, &elf.text[start..]).expect("an instruction");
        let address = elf.text_address + start as u32;
        assert!(
            marks.contains_key(&address) || without.contains(&found.form),
            "{name}, {address:#x}: no mark"
        );
        start += size;
    }
    marks.into_values().collect()
}

/// One function for each kind of instruction that could lose its mark on the way.
pub fn check_kinds(isa: &str, model: &TargetModel, tools: &Tools) {
    let names = Names::new(isa, model);
    let operation = |mark: &Mark| match names.0[&mark.rule].pattern {
        Node::Operation(operation, _) => Some(operation),
        _ => None,
    };
    let is_branch = |mark: &Mark| operation(mark) == Some(Operation::Branch);
    let has = |purpose| move |mark: &Mark| mark.purposes.contains(&purpose);

    let swapped = "define i32 @g(i32 %a, i32 %b) noinline {
          %x = sub i32 %a, %b
          ret i32 %x
        }
        define i32 @f(i32 %a, i32 %b) {
          %x = call i32 @g(i32 %b, i32 %a)
          %y = add i32 %x, 1
          ret i32 %y
        }";
    let found = marks_of(&names, model, tools, "copies", swapped, &[], false);
    assert!(found.iter().any(has(Purpose::Copy)), "{found:?}");

    // An ISA without an instruction for this has a branch.
    let chosen = "define i32 @f(i32 %a, i32 %b, i32 %x, i32 %y) {
          %c = icmp slt i32 %a, %b
          %z = select i1 %c, i32 %x, i32 %y
          ret i32 %z
        }";
    marks_of(&names, model, tools, "select", chosen, &[], false);

    // LLVM turns one of the two around.
    for (name, targets) in [("near", "%one, label %two"), ("turned", "%two, label %one")] {
        let ir = format!(
            "define void @f(i32 %a, i32 %b, ptr %p) {{
               %c = icmp slt i32 %a, %b
               br i1 %c, label {targets}
             one:
               store volatile i32 %a, ptr %p
               br label %two
             two:
               store volatile i32 %b, ptr %p
               ret void
             }}"
        );
        let found = marks_of(&names, model, tools, name, &ir, &[], false);
        assert!(found.iter().any(is_branch), "{name}: {found:?}");
    }

    // The branch is a pseudo-instruction first, whose mark is read again.
    if rules::has_test_rules(isa) {
        let ir = "define i32 @f(i32 %x, ptr %p, i32 %y) {
              %sum = add i32 %x, 81
              %left = xor i32 %sum, %y
              %right = xor i32 %y, 5
              %c = icmp eq i32 %left, %right
              br i1 %c, label %far, label %near
            near:
              store volatile i32 %x, ptr %p
              ret i32 2
            far:
              ret i32 1
            }";
        let mut found = marks_of(&names, model, tools, "like-a-purpose", ir, &[], false);
        found.retain(|mark| mark.rule == test_rules::LIKE_A_PURPOSE);
        assert!(!found.is_empty());
        assert!(
            found.iter().all(|mark| mark.purposes.is_empty()),
            "{found:?}"
        );
    }

    // Both blocks are longer than the reach, so that LLVM cannot put a short one first. They
    // differ, because LLVM would join them.
    let [stores, others] =
        ["%a", "%b"].map(|value| format!("store volatile i32 {value}, ptr %p\n").repeat(150));
    let far = format!(
        "define i32 @f(i32 %a, i32 %b, ptr %p) {{
           %c = icmp slt i32 %a, %b
           br i1 %c, label %far, label %near
         near:
           {stores}
           ret i32 2
         far:
           {others}
           ret i32 1
         }}"
    );
    let reach = format!("-{}-test-reach=256", model.names.triple);
    let found = marks_of(&names, model, tools, "far", &far, &[&reach], true);
    assert!(found.iter().any(is_branch), "{found:?}");
    assert!(found.iter().any(has(Purpose::LongJump)), "{found:?}");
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
    let names = Names::new(isa, model);
    let marks = marks_of(&names, model, tools, "own", &ir, &[], false);
    let mut stores: BTreeMap<_, Vec<&Mark>> = BTreeMap::new();
    for mark in &marks {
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

/// The places are counted by hand. The linker keeps `f`, `g` and `h`.
pub fn check_uses(isa: &str, model: &TargetModel, tools: &Tools) {
    // Only this ISA has a `combine` rule that applies without an option.
    if !rules::has_test_rules(isa) {
        return;
    }
    // In `h`, the `combine` rule makes the same `xor` that is there already, and then LLVM sees
    // that nothing needs either of them.
    let ir = "define i32 @f(i32 %a, i32 %b, ptr %p) {
          %first = getelementptr i32, ptr %p, i32 1
          %second = getelementptr i32, ptr %p, i32 2
          %one = and i32 %a, %b
          store volatile i32 %one, ptr %first
          %c = load volatile i32, ptr %first
          %two = and i32 %c, %a
          store volatile i32 %two, ptr %second
          %d = load volatile i32, ptr %second
          %three = and i32 %c, %d
          store volatile i32 %three, ptr %first
          %byte = trunc i32 %c to i8
          %wide = sext i8 %byte to i32
          ret i32 %wide
        }
        define i32 @g(i32 %a) {
          %either = or i32 %a, 77
          %both = and i32 %a, 77
          %difference = sub i32 %either, %both
          ret i32 %difference
        }
        define i32 @h(i32 %a, i32 %b) {
          %either = or i32 %a, 77
          %both = and i32 %a, 77
          %difference = sub i32 %either, %both
          %other = xor i32 %a, 77
          %nothing = xor i32 %difference, %other
          %four = and i32 %a, %b
          %r = or i32 %four, %nothing
          ret i32 %r
        }
        define i32 @removed(i32 %a, i32 %b) {
          %x = and i32 %a, %b
          %y = or i32 %x, %b
          ret i32 %y
        }";
    let only_used = [programs::ONLY_USED, "-u", "g", "-u", "h"];
    let program = linked(
        model,
        tools,
        "uses",
        ir,
        &["-function-sections"],
        &only_used,
    );
    let mut found = uses(&fs::read(&program).unwrap()).unwrap();
    // How many copies there are is a choice of LLVM.
    found.remove("copy");
    let expected = [
        ("and", 4),
        // The 77 in `g`.
        ("constant_small", 1),
        ("load32_offset", 2),
        // The rewrite, and then the two rules for its result.
        ("sext8", 1),
        ("shl_constant", 1),
        ("shrs_constant", 1),
        ("store32_offset", 3),
        (test_rules::USUAL, 2),
        // Only that of `g` is left.
        ("xor", 1),
    ];
    let expected = expected.map(|(rule, places)| (rule.to_owned(), places));
    assert_eq!(found, BTreeMap::from(expected));
}
