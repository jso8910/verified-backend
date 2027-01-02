//! The marks that say which rule wrote each instruction must be right, and must not change the
//! code. The compiler itself stops if an instruction that only rules write has none.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use ::rules::{Node, Rule, operation::Operation, outline::Outline};
use harness::patterns;
use model::TargetModel;
use programs::{
    Output, in_parallel,
    measure::{Function, LEVELS, Mark, Purpose, Time, loads_the_same, marks, operations, uses},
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
    /// The cycles of the instructions, by their purposes and whether they have a root.
    cycles: BTreeMap<(BTreeSet<Purpose>, bool), u64>,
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
        assert!(
            operations(&normal).unwrap().is_empty(),
            "{name}: operations without the option"
        );

        let mut seen = names.check(model, &programs[1], &marks(&marked).unwrap());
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
        // This also finds a root that is missing.
        let functions = operations(&marked).unwrap();
        assert!(!functions.is_empty(), "{name}: no operations");
        for function in functions.values() {
            for number in function.operations.keys() {
                tree(function, *number);
            }
        }
        let rooted = functions.values().flat_map(|function| &function.roots);
        let rooted: BTreeSet<u32> = rooted.map(|(address, _)| *address).collect();
        let executed = exit.executed.unwrap();
        for (address, mark) in marks(&marked).unwrap() {
            let kind = (mark.purposes, rooted.contains(&address));
            *seen.cycles.entry(kind).or_default() += executed.get(&address).unwrap_or(&0);
        }
        seen
    });
    let mut cycles: BTreeMap<_, u64> = BTreeMap::new();
    for (kind, count) in seen.iter().flat_map(|seen| &seen.cycles) {
        *cycles.entry(kind).or_default() += count;
    }
    for ((purposes, has_root), count) in cycles {
        println!("cycles of rules, for {purposes:?}, with a root: {has_root}: {count}");
    }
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

/// Compiles files of LLVM IR with marks and links them, because before that, an instruction with
/// an address can be one that does not exist.
fn linked(
    model: &TargetModel,
    tools: &Tools,
    name: &str,
    files: &[&str],
    options: &[&str],
    for_the_linker: &[&str],
) -> PathBuf {
    let mark = option(model);
    let objects = files.iter().enumerate().map(|(index, ir)| {
        let file = tools.write(&format!("marks-{name}-{index}.ll"), ir);
        let object = tools.path(&format!("marks-{name}-{index}.o"));
        let output = ["-filetype=obj", "-o", object.to_str().unwrap()];
        let options = [&["-O2", &mark], options, &output[..]].concat();
        tools.llc(&options, &file).succeeded();
        object
    });
    let objects: Vec<_> = objects.collect();
    let options = [&["-e", "f"], for_the_linker].concat();
    let program = programs::link(tools, &format!("marks-{name}"), &objects, &[], &options);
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
    let program = linked(model, tools, name, &[ir], options, &[]);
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

/// Two functions with a branch around a block. LLVM turns one of the two around.
fn branches() -> [(&'static str, String); 2] {
    [("near", "%one, label %two"), ("turned", "%two, label %one")].map(|(name, targets)| {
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
        (name, ir)
    })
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

    for (name, ir) in branches() {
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
        &[ir],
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

/// An operation with all that it needs, such as `(add (shl $_ 2) $_)`.
fn tree(function: &Function, number: u32) -> String {
    let mut parts = function.operations[&number].tree.split('$');
    let mut whole = parts.next().unwrap().to_owned();
    for part in parts {
        let end = part.find(|c: char| !c.is_ascii_digit()).unwrap();
        match &part[..end] {
            "" => whole += "$",
            number => whole += &tree(function, number.parse().unwrap()),
        }
        whole += &part[end..];
    }
    whole
}

/// What each root with instructions covers, and the rules of its instructions in the order of
/// the code, without copies. In the order of the first instructions.
fn covered(program: &[u8], function: &Function) -> Vec<(Vec<String>, Vec<String>)> {
    let marks = marks(program).unwrap();
    let mut roots = vec![];
    for root in function.roots.values() {
        if !roots.contains(root) {
            roots.push(*root);
        }
    }
    let describe = |root: u32| {
        let covered = function.covered[&root].iter();
        let of_root = function.roots.iter().filter(|(_, other)| **other == root);
        let rules = of_root.map(|(address, _)| &marks[address]);
        let rules = rules.filter(|mark| !mark.purposes.contains(&Purpose::Copy));
        (
            covered.map(|number| tree(function, *number)).collect(),
            rules.map(|mark| mark.rule.clone()).collect(),
        )
    };
    roots.into_iter().map(describe).collect()
}

/// How many instructions without copies are at places where a pattern fits, and how many of them
/// only calculate something that other operations need too.
fn counted(model: &TargetModel, program: &[u8], function: &Function, pattern: &str) -> [u64; 2] {
    let marks = marks(program).unwrap();
    let count = |address| u64::from(!marks[&address].purposes.contains(&Purpose::Copy));
    let ran = function.clone().ran(count).expect("instructions");
    let function = patterns::Function::new(model, Arc::new(ran)).unwrap();
    let found = function.cycles(&Outline::parse(model, pattern).unwrap());
    [found.all, found.elsewhere]
}

/// Which operations the instructions calculate. All is counted by hand.
pub fn check_operations(isa: &str, model: &TargetModel, tools: &Tools) {
    if !rules::has_test_rules(isa) {
        return;
    }
    let functions = |name: &str, files: &[&str], options: &[&str]| {
        let program = linked(model, tools, name, files, options, &[]);
        let program = fs::read(program).unwrap();
        let functions = operations(&program).unwrap();
        let functions = functions.into_values();
        let found = functions.map(|function| (covered(&program, &function), function));
        (found.collect::<Vec<_>>(), program)
    };
    let strings = |texts: &[&str]| -> Vec<String> { texts.iter().map(|s| s.to_string()).collect() };
    let [(near, near_ir), (turned, turned_ir)] = branches();
    // The instructions at the places of a pattern, and those of them that are needed elsewhere.
    // So what a pattern fits here is the same as what the rules above fit in the compiler.
    let patterns: BTreeMap<&str, &[(&str, [u64; 2])]> = BTreeMap::from([
        (
            "chain",
            &[
                ("(add _ (add _ _))", [3, 0]),
                ("(add (add (add _ _) _) _)", [3, 0]),
                ("(add _ #_)", [0, 0]),
            ][..],
        ),
        (
            "two-uses",
            &[
                ("(shl _ #_)", [1, 0]),
                ("(sub (shl _ #_) _)", [2, 1]),
                ("(sub _ (shl _ #_))", [0, 0]),
                ("(xor (shl _ _) _)", [2, 1]),
                ("(xor (sub (shl _ _) _) _)", [3, 1]),
            ],
        ),
        (
            "shared-address",
            &[
                ("(add _ #_)", [2, 0]),
                ("(store32 (add _ #_) _)", [2, 0]),
                ("(store32 _ _)", [2, 0]),
            ],
        ),
        (
            "sign-extended",
            &[("(sext8 _)", [2, 0]), ("(shrs (shl _ #_) #_)", [0, 0])],
        ),
        (
            "sign-extended-20",
            &[("(shrs (shl _ #_) #_)", [2, 0]), ("(shl _ #_)", [2, 0])],
        ),
        ("own-variable", &[("(store32 (add _ #_) _)", [1, 0])]),
        (
            near,
            &[
                ("(branch (ges _ _) _)", [2, 0]),
                ("(branch (lts _ _) _)", [0, 0]),
                // An address without an addition fits the rule with an offset.
                ("(store32 (add _ #_) _)", [2, 0]),
                ("(store32 (add _ _) _)", [0, 0]),
                ("(store32 _ (add _ #_))", [0, 0]),
            ],
        ),
        (
            turned,
            &[
                ("(branch (lts _ _) _)", [2, 0]),
                ("(branch (gts _ _) _)", [2, 0]),
                ("(lts _ _)", [2, 0]),
            ],
        ),
        (
            "turned-later",
            &[
                ("(branch (ges _ _) _)", [2, 0]),
                ("(branch (lts _ _) _)", [0, 0]),
            ],
        ),
        ("comparison", &[("(lts _ _)", [4, 0])]),
        ("select", &[("(select (lts _ _) _ _)", [2, 0])]),
        (
            "swapped",
            &[
                // The pattern of the rule, and the same as the program has it.
                ("(branch (eq (xor (add _ #_) _) (xor _ #_)) _)", [3, 0]),
                ("(branch (eq (xor _ #_) (xor _ (add _ #_))) _)", [3, 0]),
                ("(branch (eq (xor _ (sub _ _)) _) _)", [0, 0]),
            ],
        ),
        (
            "unsigned",
            &[
                ("(branch (ltu _ _) _)", [2, 0]),
                ("(branch (gtu _ _) _)", [2, 0]),
                ("(branch (geu _ _) _)", [0, 0]),
            ],
        ),
    ]);
    let (mut wrong, mut compared) = (vec![], 0);
    for (name, ir, expected) in [
        (
            "chain",
            "define i32 @f(i32 %a, i32 %b, i32 %c) {
               %x = add i32 %a, %b
               %y = add i32 %x, %c
               %z = add i32 %y, %b
               ret i32 %z
             }",
            &[
                (&["(add $_ $_)"][..], &["add"][..]),
                (&["(add (add $_ $_) $_)"], &["add"]),
                (&["(add (add (add $_ $_) $_) $_)"], &["add"]),
            ][..],
        ),
        (
            "two-uses",
            "define i32 @f(i32 %a, i32 %b, i32 %c) {
               %s = shl i32 %a, 2
               %x = sub i32 %s, %b
               %y = xor i32 %x, %s
               ret i32 %y
             }",
            &[
                (&["(shl $_ 2)"], &["shl_constant"]),
                (&["(sub (shl $_ 2) $_)"], &["sub"]),
                (&["(xor (sub (shl $_ 2) $_) (shl $_ 2))"], &["xor"]),
            ],
        ),
        // Both stores calculate the address themselves.
        (
            "shared-address",
            "define void @f(ptr %p, i32 %a, i32 %b) {
               %q = getelementptr i8, ptr %p, i32 8
               store volatile i32 %a, ptr %q
               store volatile i32 %b, ptr %q
               ret void
             }",
            &[
                (
                    &["(add $_ 8)", "(store32 (add $_ 8) $_)"],
                    &["store32_offset"],
                ),
                (
                    &["(add $_ 8)", "(store32 (add $_ 8) $_)"],
                    &["store32_offset"],
                ),
            ],
        ),
        // A rewrite, and an operation that the reader makes of two.
        (
            "sign-extended",
            "define i32 @f(i32 %a) {
               %x = shl i32 %a, 24
               %y = ashr i32 %x, 24
               ret i32 %y
             }",
            &[(&["(sext8 $_)"], &["shl_constant", "shrs_constant"])],
        ),
        (
            "sign-extended-20",
            "define i32 @f(i32 %a) {
               %x = shl i32 %a, 12
               %y = ashr i32 %x, 12
               ret i32 %y
             }",
            &[(
                &["(shrs (shl $_ 12) 12)"],
                &["shl_constant", "shrs_constant"],
            )],
        ),
        // The program's own stack variable.
        (
            "own-variable",
            "define void @f(i32 %a) {
               %own = alloca [4 x i32]
               %q = getelementptr i8, ptr %own, i32 8
               store volatile i32 %a, ptr %q
               ret void
             }",
            &[(
                &["(add $_ 8)", "(store32 (add $_ 8) $_)"],
                &["store32_sp_offset"],
            )],
        ),
        // LLVM inverts the first of the two before the selection. The rule with an offset also
        // fits an address without one, and costs the same as that without.
        (
            near,
            &near_ir,
            &[
                (
                    &["(ges $_ $_)", "(branch (ges $_ $_) @_)"],
                    &["branch_ges", "branch_ges"],
                ),
                (&["(store32 $_ $_)"], &["store32_offset"]),
                (&["(store32 $_ $_)"], &["store32_offset"]),
            ],
        ),
        (
            turned,
            &turned_ir,
            &[
                (
                    &["(lts $_ $_)", "(branch (lts $_ $_) @_)"],
                    &["branch_lts", "branch_lts"],
                ),
                (&["(store32 $_ $_)"], &["store32_offset"]),
                (&["(store32 $_ $_)"], &["store32_offset"]),
            ],
        ),
        // LLVM puts the usual block first, and so turns the branch around after the selection.
        (
            "turned-later",
            "define void @f(i32 %a, i32 %b, ptr %p) {
               %c = icmp slt i32 %a, %b
               br i1 %c, label %rare, label %usual, !prof !0
             rare:
               store volatile i32 %a, ptr %p
               ret void
             usual:
               store volatile i32 %b, ptr %p
               ret void
             }
             !0 = !{!\"branch_weights\", i32 1, i32 1000}",
            &[
                (
                    &["(ges $_ $_)", "(branch (ges $_ $_) @_)"],
                    &["branch_lts", "branch_lts"],
                ),
                (&["(store32 $_ $_)"], &["store32_offset"]),
                (&["(store32 $_ $_)"], &["store32_offset"]),
            ],
        ),
        // The selector adds a branch and both results.
        (
            "comparison",
            "define i32 @f(i32 %a, i32 %b) {
               %c = icmp slt i32 %a, %b
               %r = zext i1 %c to i32
               ret i32 %r
             }",
            &[(
                &["(lts $_ $_)"],
                &[
                    "constant_small",
                    "branch_lts",
                    "branch_lts",
                    "constant_small",
                ],
            )],
        ),
        (
            "select",
            "define i32 @f(i32 %a, i32 %b, i32 %x) {
               %c = icmp slt i32 %a, %b
               %z = select i1 %c, i32 %x, i32 %b
               ret i32 %z
             }",
            &[(
                &["(lts $_ $_)", "(select (lts $_ $_) $_ $_)"],
                &["branch_lts", "branch_lts"],
            )],
        ),
        // The comparison and both `xor` have their operands the other way round than the rule.
        (
            "swapped",
            "define void @f(i32 %a, i32 %b, ptr %p) {
               %sum = add i32 %a, 81
               %left = xor i32 %b, %sum
               %right = xor i32 %b, 5
               %c = icmp eq i32 %right, %left
               br i1 %c, label %two, label %one
             one:
               store volatile i32 %a, ptr %p
               br label %two
             two:
               ret void
             }",
            &[
                (
                    &[
                        "(add $_ 81)",
                        "(xor $_ (add $_ 81))",
                        "(xor $_ 5)",
                        "(eq (xor $_ 5) (xor $_ (add $_ 81)))",
                        "(branch (eq (xor $_ 5) (xor $_ (add $_ 81))) @_)",
                    ],
                    &[test_rules::LIKE_A_PURPOSE; 3],
                ),
                (&["(store32 $_ $_)"], &["store32_offset"]),
            ],
        ),
        (
            "unsigned",
            "define void @f(i32 %a, i32 %b, ptr %p) {
               %c = icmp ugt i32 %a, %b
               br i1 %c, label %two, label %one
             one:
               store volatile i32 %a, ptr %p
               br label %two
             two:
               ret void
             }",
            &[
                (
                    &["(gtu $_ $_)", "(branch (gtu $_ $_) @_)"],
                    &["branch_ltu", "branch_ltu"],
                ),
                (&["(store32 $_ $_)"], &["store32_offset"]),
            ],
        ),
    ] {
        let (found, program) = functions(&format!("operations-{name}"), &[ir], &[]);
        let [(found, function)] = &found[..] else {
            panic!("{name}: {found:?}");
        };
        let expected = expected.iter();
        let expected: Vec<(Vec<String>, Vec<String>)> = expected
            .map(|(covered, rules)| (strings(covered), strings(rules)))
            .collect();
        if found != &expected {
            wrong.push(format!("{name}:\n  {found:?}\ninstead of\n  {expected:?}"));
        }
        for (pattern, expected) in patterns[name] {
            let found = counted(model, &program, function, pattern);
            if found != *expected {
                wrong.push(format!("{name}, {pattern}: {found:?}, not {expected:?}"));
            }
        }
        compared += 1;
    }
    assert_eq!(compared, patterns.len());
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));

    // Two functions with the same name, and the same numbers of their operations.
    let files = [("f", "g", "add"), ("g", "same", "xor")].map(|(name, other, operation)| {
        let outside = match other {
            "g" => "declare i32 @g(i32, i32)",
            _ => "",
        };
        format!(
            "{outside}
             define internal i32 @same(i32 %a, i32 %b) noinline {{
               %x = {operation} i32 %a, %b
               ret i32 %x
             }}
             define i32 @{name}(i32 %a, i32 %b) {{
               %x = call i32 @same(i32 %a, i32 %b)
               %y = call i32 @{other}(i32 %x, i32 %b)
               ret i32 %y
             }}"
        )
    });
    let files = files.each_ref().map(|file| &**file);
    let (found, program) = functions("operations-same-name", &files, &[]);
    let expected = ["add", "xor"].map(|name| {
        let tree = format!("({name} $_ $_)");
        vec![(vec![tree], strings(&[name]))]
    });
    assert!(
        found.iter().map(|(found, _)| found).eq(&expected),
        "{found:?}"
    );
    assert!(found[0].1.covered.keys().eq(found[1].1.covered.keys()));
    for ((_, function), expected) in found.iter().zip([[1, 0], [0, 0]]) {
        assert_eq!(counted(model, &program, function, "(add _ _)"), expected);
    }
}
