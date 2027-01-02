//! The tool `compile`, with [`StandIn`] in place of LLVM. A test on the server uses the real one.
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Instant,
};

use harness::{
    Compiler,
    log::CompilerNote,
    tools::{Compiled, FunctionAssembly},
};

use super::{
    compiler::{PROGRAM, StandIn, machine_number, rv32im},
    *,
};

const ADD: &str = "select add\n  (add $a $b)\n  ADD rd=$dst rs1=$a rs2=$b";
const SUB: &str = "select sub\n  (sub $a $b)\n  SUB rd=$dst rs1=$a rs2=$b";
const WRONG: &str = "select or\n  (or $a $b)\n  XOR rd=$dst rs1=$a rs2=$b";
/// The first rule with a pseudo-instruction, so LLVM must be built for it.
const BRANCH: &str = "select branch_eq\n  (branch (eq $a $b) @l)\n  BEQ rs1=$a rs2=$b target=@l";

/// For Lanai. The operands cannot be the register with the flags, so it needs a class.
const NE_WITH_FLAGS: &str =
    "select ne\n  (ne $a $b)\n  SUBS_R rs1=$a rs2=$b rd=r0\n  SCC rd=$dst cond=ne";
const NE_WITHOUT_FLAGS: &str = "select ne\n  (ne $a $b)\n  XOR_R rs1=$a rs2=$b rd=$t\n  \
     SUB_R rs1=r0 rs2=$t rd=$n\n  OR_R rs1=$t rs2=$n rd=$s\n  SH_RI rs1=$s imm=-31 rd=$dst";

fn lanai() -> Target {
    let machine = Box::leak(Box::new(isa_lanai::machine()));
    let abi = Box::leak(Box::new(isa_lanai::abi::abi()));
    Box::leak(Box::new(TargetModel::derive(machine, abi).unwrap()))
}

/// A run in which the agent `a` has all entries, with a stand-in beside it.
fn with_stand_in(name: &str) -> (Run<'static>, StandIn, PathBuf) {
    let folder = folder(name);
    let stand_in = StandIn::new(rv32im(), &folder.join("stand-in"));
    let run = start_alone(rv32im(), &folder).with_compiler(stand_in.compiler.clone());
    (run, stand_in, folder)
}

/// Every answer is checked for paths of this computer.
fn call(run: &Run, more: Value) -> Result<Answer, String> {
    let mut arguments = json!({ "program": PROGRAM });
    let all = arguments.as_object_mut().unwrap();
    all.extend(more.as_object().unwrap().clone());
    let answer = run.call_json("a", "compile", &arguments);
    let text = json!(answer).to_string();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2);
    for path in [root.unwrap().to_str().unwrap(), "/home", "target/"] {
        assert!(!text.contains(path), "{text}");
    }
    answer
}

fn compiled(run: &Run) -> Compiled {
    match call(run, json!({ "wait": true })) {
        Ok(Answer::Compiled(compiled)) => compiled,
        other => panic!("{other:?}"),
    }
}

fn function(run: &Run, more: Value) -> FunctionAssembly {
    match call(run, more) {
        Ok(Answer::Function(function)) => function,
        other => panic!("{other:?}"),
    }
}

fn is_building(run: &Run) -> bool {
    match call(run, json!({})) {
        Ok(Answer::Building(building)) => {
            assert!(!building.is_ready && building.note.contains("has started"));
            true
        }
        Ok(Answer::Compiled(_)) => false,
        other => panic!("{other:?}"),
    }
}

/// What only the log says about failures, and the wrong program.
fn failures(folder: &Path) -> Vec<(String, Option<String>)> {
    let failures = lines(folder)
        .into_iter()
        .filter_map(|line| match line.event {
            Event::CompilerFailed {
                why, wrong_program, ..
            } => Some((why, wrong_program)),
            _ => None,
        });
    failures.collect()
}

fn notes(folder: &Path) -> Vec<CompilerNote> {
    let notes = lines(folder)
        .into_iter()
        .filter_map(|line| match line.event {
            Event::CompilerNoted { note, .. } => Some(note),
            _ => None,
        });
    notes.collect()
}

/// Until the condition holds.
fn wait_for(is_done: impl Fn() -> bool) {
    let start = Instant::now();
    while !is_done() {
        assert!(start.elapsed() < LIMIT);
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn shows_a_program_and_its_functions() {
    let (run, stand_in, folder) = with_stand_in("compile-shows");
    add(&run, "a", &[ADD, SUB]);
    assert!(!submit(&run, "a", &[WRONG]).is_done);
    let answer = compiled(&run);
    assert_eq!((&*answer.program, answer.size), (PROGRAM, 592));
    assert_eq!((answer.instructions, answer.stopped), (Some(395), None));
    // The same as in the test of the simulator for this program.
    assert_eq!(answer.cycles, Some(644));
    // Only proved rules, without their authors.
    assert_eq!(answer.rules, ["add", "sub"]);
    assert_eq!(answer.functions, ["main", "helper"]);

    let main = function(&run, json!({ "function": "main" }));
    assert_eq!(main.assembly, "main: # @main\n\tadd\n\tsub");
    assert_eq!((&*main.function, main.lines_left_out), ("main", 0));
    for (level, option) in [(None, "-O2"), (Some("-O2"), "-O2"), (Some("-Os"), "-Os")] {
        let mut arguments = json!({ "function": "helper" });
        if let Some(level) = level {
            arguments["level"] = level.into();
        }
        let helper = function(&run, arguments);
        assert_eq!(helper.assembly, format!("helper: # @helper\n\t{option}"));
    }
    let error = call(&run, json!({ "function": "nothing" })).unwrap_err();
    assert!(error.contains("main, helper"), "{error}");
    assert!(call(&run, json!({ "level": "-O3" })).is_err());

    // A program of the benchmark is no other name than one that does not exist.
    let unknown = |name: &str| call(&run, json!({ "program": name })).unwrap_err();
    let expected = unknown("nothing");
    for name in ["picojpeg", "statemate", "runtime", "../c/crc32", "crc32.c"] {
        assert_eq!(unknown(name), expected);
    }
    // Only LLVM's own rules could reach the limit of combining steps, so no agent hears of it.
    assert!(!stand_in.place.join("limit-is-error").exists());
    assert_eq!(stand_in.builds().len(), 1);
    assert_eq!(failures(&folder), []);
}

/// The compiler loads other rules, unless LLVM does not know a pseudo-instruction yet.
#[test]
fn builds_llvm_only_if_a_rule_needs_it() {
    let (run, stand_in, folder) = with_stand_in("compile-builds");
    run.prepare_compiler().unwrap();
    assert_eq!(compiled(&run).rules, [""; 0]);
    add(&run, "a", &[ADD]);
    assert!(!is_building(&run));
    let added = add(&run, "a", &[SUB]);
    assert_eq!(compiled(&run).rules, ["add", "sub"]);
    assert_eq!(stand_in.builds().len(), 1);

    stand_in.write("hold", "");
    add(&run, "a", &[BRANCH]);
    assert!(is_building(&run) && is_building(&run));
    // The others go on, also with rules.
    let other = SUB.replace("sub\n", "sub_again\n");
    replace(&run, "a", &[&id("sub", &added)], &[&other]);
    // Several agents at once.
    thread::scope(|scope| {
        let asking = [(); 3].map(|()| scope.spawn(|| assert!(is_building(&run))));
        scope.spawn(|| assert_eq!(compiled(&run).rules, ["add", "branch_eq", "sub_again"]));
        wait_for(|| stand_in.builds().len() == 2);
        thread::sleep(Duration::from_millis(100));
        // A busy computer can start a thread late, so the build waits until all have asked.
        wait_for(|| asking.iter().all(|thread| thread.is_finished()));
        stand_in.remove("hold");
    });
    assert_eq!(stand_in.builds().len(), 2);
    assert_eq!(failures(&folder), []);
}

/// Also after the program was stopped or killed.
#[test]
fn only_one_build_of_a_run_goes_on() {
    let (run, stand_in, folder) = with_stand_in("compile-one-build");
    // A build of an earlier start that was killed still has the lock.
    let place = folder.join(RUN).join("compiler");
    fs::create_dir_all(&place).unwrap();
    let lock = fs::File::create(place.join("lock.txt")).unwrap();
    lock.try_lock().unwrap();
    assert!(is_building(&run) && is_building(&run));
    assert_eq!(stand_in.builds().len(), 0);
    drop(lock);
    stand_in.write("hold", "");
    wait_for(|| is_building(&run) && stand_in.builds().len() == 1);
    // The build has the lock itself, so it keeps it if this program is killed.
    let lock = fs::File::open(place.join("lock.txt")).unwrap();
    assert!(lock.try_lock().is_err());

    // A build ends with its run, and nobody takes what it has left for a complete one.
    drop(run);
    let build = Path::new("/proc").join(&stand_in.builds()[0]);
    wait_for(|| !build.exists());
    let run = resume(rv32im(), &folder).with_compiler(stand_in.compiler.clone());
    wait_for(|| is_building(&run) && stand_in.builds().len() == 2);
    stand_in.remove("hold");
    compiled(&run);

    // A complete one is used again.
    drop(run);
    let run = resume(rv32im(), &folder).with_compiler(stand_in.compiler.clone());
    compiled(&run);
    assert_eq!(stand_in.builds().len(), 2);
    assert_eq!(failures(&folder), []);
}

/// It can have new objects and old programs, and only the missing file shows that.
#[test]
fn a_build_that_was_stopped_is_not_used() {
    let (run, stand_in, folder) = with_stand_in("compile-stopped-build");
    compiled(&run);
    stand_in.write("hold", "");
    add(&run, "a", &[BRANCH]);
    assert!(is_building(&run));
    wait_for(|| stand_in.builds().len() == 2);
    let target = folder.join(RUN).join("compiler/targets/VBRv32im");
    let header = target.join("Trial/RuleTable.h");
    fs::copy(header, stand_in.compiler.build.join("Rules.o")).unwrap();
    drop(run);
    stand_in.remove("hold");
    let run = resume(rv32im(), &folder).with_compiler(stand_in.compiler.clone());
    assert_eq!(compiled(&run).rules, ["branch_eq"]);
    assert_eq!(stand_in.builds().len(), 3);
}

/// Somebody can do that while the run is stopped. The file that says that the build is
/// complete is still there.
#[test]
fn a_deleted_build_is_made_again() {
    let (run, stand_in, folder) = with_stand_in("compile-deleted-build");
    compiled(&run);
    drop(run);
    fs::remove_dir_all(&stand_in.compiler.build).unwrap();
    let run = resume(rv32im(), &folder).with_compiler(stand_in.compiler.clone());
    compiled(&run);
    assert_eq!(stand_in.builds().len(), 2);
    assert_eq!(failures(&folder), []);
}

/// The log and the next answer say it once, also if other rules have started a new build.
#[test]
fn a_failed_build_is_reported_after_the_rules_changed() {
    let (run, stand_in, folder) = with_stand_in("compile-failed-before");
    let fail = |builds: usize| {
        wait_for(|| stand_in.builds().len() == builds);
        let build = Path::new("/proc").join(&stand_in.builds()[builds - 1]);
        // Until this program asks for its result, only the state shows that it has ended.
        wait_for(|| fs::read_to_string(build.join("stat")).is_ok_and(|s| s.contains(") Z ")));
    };
    stand_in.write("no-build", "SECRET /home/me/x.cpp\n");
    run.prepare_compiler().unwrap();
    fail(1);
    add(&run, "a", &[ADD]);
    stand_in.write("hold", "");
    let Ok(Answer::Building(building)) = call(&run, json!({ "wait": true })) else {
        panic!("another build has started");
    };
    assert!(building.note.contains("last build of the compiler failed"));
    assert!(!building.is_ready && !building.note.contains("SECRET"));
    let failures = || failures(&folder);
    assert_eq!(failures().len(), 1);
    assert!(failures()[0].0.contains("SECRET"));
    assert!(is_building(&run));
    assert_eq!(failures().len(), 1);

    // Nobody asks after the second one, so only the log has it.
    stand_in.remove("hold");
    fail(2);
    run.remove_compiler().unwrap();
    assert_eq!(failures().len(), 2);
}

/// Without `wait`, a call does not wait until another one has compiled everything.
#[test]
fn a_call_does_not_wait_for_another_one() {
    let (run, stand_in, folder) = with_stand_in("compile-busy");
    compiled(&run);
    stand_in.write("hold-program", "");
    thread::scope(|scope| {
        let first = scope.spawn(|| call(&run, json!({})));
        wait_for(|| stand_in.place.join("held").exists());
        let Ok(Answer::Building(building)) = call(&run, json!({})) else {
            panic!("the first call still has the compiler");
        };
        assert!(building.note.starts_with("Another call"));
        assert!(!first.is_finished());
        stand_in.remove("hold-program");
        assert!(matches!(first.join().unwrap(), Ok(Answer::Compiled(_))));
    });
    assert_eq!(failures(&folder), []);
}

#[test]
fn a_failed_build_waits_for_other_rules() {
    let (run, stand_in, folder) = with_stand_in("compile-no-build");
    stand_in.write("no-build", "SECRET /home/me/x.cpp\n");
    for _ in 0..2 {
        let error = call(&run, json!({ "wait": true })).unwrap_err();
        assert!(
            error.contains("the build of the compiler failed"),
            "{error}"
        );
        assert!(!error.contains("SECRET"), "{error}");
    }
    assert_eq!(stand_in.builds().len(), 1);
    let failures = failures(&folder);
    assert!(failures[0].0.contains("SECRET") && failures[0].1.is_none());
    stand_in.remove("no-build");
    add(&run, "a", &[ADD]);
    assert_eq!(compiled(&run).rules, ["add"]);
    assert_eq!(stand_in.builds().len(), 2);
}

#[test]
fn says_whose_mistake_a_failure_is() {
    const UNSUPPORTED: &str = "/home/me/a.c:1:1: error: in function 'f': this operation is not \
                               supported: G_MUL\n";
    let (run, stand_in, folder) = with_stand_in("compile-failures");
    compiled(&run);
    // A missing rule, also for a function that the program calls.
    stand_in.write("errors", UNSUPPORTED);
    let error = call(&run, json!({})).unwrap_err();
    assert!(
        error.contains("in function 'f'") && error.contains("G_MUL"),
        "{error}"
    );
    stand_in.remove("errors");

    // The error of the generator names a file.
    let described = folder
        .join(RUN)
        .join("compiler/targets/VBRv32im/Trial/Described.txt");
    let right = fs::read(&described).unwrap();
    fs::write(&described, "damaged").unwrap();
    let or = "select or\n  (or $a $b)\n  OR rd=$dst rs1=$a rs2=$b";
    add(&run, "a", &[or]);
    let error = call(&run, json!({})).unwrap_err();
    assert!(error.contains("(a file) is damaged"), "{error}");
    fs::write(&described, right).unwrap();

    stand_in.write("library-errors", UNSUPPORTED);
    stand_in.write("no-link", "ld.lld: error: undefined symbol: g\n");
    add(&run, "a", &[ADD]);
    let error = call(&run, json!({})).unwrap_err();
    assert!(
        error.contains("C library") && error.contains("G_MUL"),
        "{error}"
    );
    assert_eq!(failures(&folder), []);

    // An error inside of the compiler. The run goes on.
    stand_in.write("errors", "error: SECRET in /home/me\n");
    let error = call(&run, json!({})).unwrap_err();
    assert!(error.contains("Your rules are not the reason"), "{error}");
    assert!(!error.contains("SECRET"), "{error}");
    let failures = failures(&folder);
    assert!(failures[0].0.contains("SECRET") && failures[0].1.is_none());
    add(&run, "a", &[SUB]);
}

/// Only if the program needs it, and only if the rules are not the reason.
#[test]
fn a_library_function_without_memory_is_made_again() {
    let (run, stand_in, folder) = with_stand_in("compile-library");
    stand_in.write("library-once", "LLVM ERROR: out of memory");
    let is_tool = |count: usize, part: &str| {
        let error = call(&run, json!({})).unwrap_err();
        assert!(error.contains("Your rules are not the reason"), "{error}");
        let failures = failures(&folder);
        assert_eq!(failures.len(), count, "{failures:?}");
        assert!(failures[count - 1].0.contains(part), "{failures:?}");
    };
    compiled(&run);
    assert!(stand_in.place.join("library-first").exists());
    // The linker fails for another reason, so the function is still missing afterwards.
    stand_in.write("no-link", "ld.lld: error: no space");
    is_tool(1, "no space");
    stand_in.remove("no-link");
    stand_in.write("needs-first", "");
    is_tool(2, "out of memory");
    compiled(&run);
    assert_eq!(failures(&folder).len(), 2);
    assert_eq!(stand_in.builds().len(), 1);

    // With other rules, it does not compile because of them. This would not change.
    stand_in.write("library-errors", "x.c:1:1: error: this is not supported");
    add(&run, "a", &[ADD]);
    for _ in 0..2 {
        let error = call(&run, json!({})).unwrap_err();
        assert!(error.contains("C library"), "{error}");
        stand_in.write("library-errors", "LLVM ERROR: this would be another error");
    }
    assert_eq!(failures(&folder).len(), 2);
}

/// All rules are proved, so the tool has a mistake.
#[test]
fn a_wrong_result_stops_the_run_until_somebody_continues_it() {
    let (run, stand_in, folder) = with_stand_in("compile-wrong");
    add(&run, "a", &[ADD]);
    let right = fs::read(stand_in.place.join("output")).unwrap();
    stand_in.write("output", "SECRET");
    let error = call(&run, json!({ "wait": true })).unwrap_err();
    assert!(
        error.contains("`crc32`") && error.contains("-O2"),
        "{error}"
    );
    assert_eq!(run.wrong_program().as_ref(), Some(&error));
    assert!(!error.contains("SECRET"));
    // The agents have used them, so the run must count them when it continues.
    let tokens = RunnerEvent::Tokens {
        agent: "a".into(),
        count: Default::default(),
    };
    run.record_runner(tokens.clone()).unwrap();
    let refused = run.call_json("a", "submit_rule", &json!({ "rules": SUB }));
    assert_eq!(refused.unwrap_err(), error);
    assert_eq!(
        run.finish(&folder.join("rules"), &versions(run.model()))
            .unwrap_err(),
        error
    );
    assert!(!folder.join("rules").exists());
    let failures = failures(&folder);
    assert_eq!(failures.len(), 1);
    assert!(failures[0].0.contains("SECRET"));
    assert_eq!(failures[0].1.as_deref(), Some("crc32 at -O2"));

    drop(run);
    stand_in.write("output", right);
    let run = resume(rv32im(), &folder).with_compiler(stand_in.compiler.clone());
    assert_eq!(run.wrong_program(), None);
    assert_eq!(run.runner_events().unwrap(), [tokens]);
    assert_eq!(compiled(&run).rules, ["add"]);
    add(&run, "a", &[SUB]);
}

/// The program begins with this instruction instead.
fn change_program(stand_in: &StandIn, instruction: u32) {
    let mut program = fs::read(stand_in.place.join("program")).unwrap();
    program[0x1000..0x1004].copy_from_slice(&instruction.to_le_bytes());
    stand_in.write("program", program);
}

#[test]
fn a_program_that_crashes_is_a_wrong_result() {
    let (run, stand_in, folder) = with_stand_in("compile-crash");
    // `lw a0, -4(zero)`: nothing is there.
    change_program(&stand_in, 0xffc0_2503);
    let error = call(&run, json!({ "wait": true })).unwrap_err();
    assert_eq!(run.wrong_program(), Some(error));
    let failures = failures(&folder);
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].1.as_deref(), Some("crc32 at -O2"));
}

#[test]
fn stops_a_program_without_an_end() {
    let (run, stand_in, folder) = with_stand_in("compile-endless");
    // It jumps to itself.
    change_program(&stand_in, 0x0000_006f);
    let answer = compiled(&run);
    assert_eq!((answer.instructions, answer.cycles), (None, None));
    assert!(answer.stopped.unwrap().contains("20000000"));
    assert_eq!(failures(&folder), []);
    // Somebody must look at it after the run.
    let stopped = CompilerNote::Stopped("crc32 at -O2".into());
    assert_eq!(notes(&folder), [stopped]);
}

/// Only the log says that the final compiler may do something else, once for these rules.
#[test]
fn a_register_class_that_no_rule_needs_is_in_the_log() {
    let model = lanai();
    let folder = folder("compile-classes");
    let stand_in = StandIn::new(model, &folder.join("stand-in"));
    let run = start_alone(model, &folder).with_compiler(stand_in.compiler.clone());
    // The program is one for RV32IM, so nothing runs it.
    let look = |run: &Run| function(run, json!({ "function": "main", "wait": true }));
    let old = add(&run, "a", &[NE_WITH_FLAGS]);
    look(&run);
    assert_eq!(notes(&folder), []);

    let new = replace(&run, "a", &[&id("ne", &old)], &[NE_WITHOUT_FLAGS]);
    assert!(new.is_done, "{new:?}");
    let answer = json!(look(&run)).to_string();
    assert!(!answer.contains("differ"), "{answer}");
    look(&run);
    let versions = || -> Vec<u64> {
        let versions = notes(&folder).into_iter().map(|note| match note {
            CompilerNote::UnneededClasses { version, warning } => {
                assert!(warning.contains("may differ"), "{warning}");
                version
            }
            other => panic!("{other:?}"),
        });
        versions.collect()
    };
    assert_eq!(versions(), [2]);
    drop(run);
    let run = resume(model, &folder).with_compiler(stand_in.compiler.clone());
    look(&run);
    assert_eq!(versions(), [2]);
    // These are other rules, which do not need it either.
    add(
        &run,
        "a",
        &["select sub\n  (sub $a $b)\n  SUB_R rs1=$a rs2=$b rd=$dst"],
    );
    look(&run);
    assert_eq!(versions(), [2, 3]);
    assert_eq!(failures(&folder), []);
}

/// The generated files and the rules stay.
#[test]
fn deletes_the_build_after_the_end() {
    let (run, stand_in, folder) = with_stand_in("compile-end");
    let build = &stand_in.compiler.build;
    let targets = folder.join(RUN).join("compiler/targets");
    add(&run, "a", &[ADD]);
    compiled(&run);
    run.write_unfinished(&folder.join("rules"), &versions(run.model()))
        .unwrap();
    assert!(build.exists());
    run.finish(&folder.join("rules"), &versions(run.model()))
        .unwrap();
    assert!(!build.exists() && targets.exists());
    assert!(call(&run, json!({})).is_err());
    assert!(!build.exists());
    assert_eq!(failures(&folder), []);
}

/// The files of `compile` are beside the log, and no other tool shows them.
#[test]
fn no_tool_reads_the_files_of_the_compiler() {
    let (run, stand_in, folder) = with_stand_in("compile-files");
    stand_in.write("no-build", "SECRET");
    call(&run, json!({ "wait": true })).unwrap_err();
    let log = folder.join(RUN).join("compiler/build.log");
    assert!(fs::read_to_string(&log).unwrap().contains("SECRET"));
    for path in [
        log.to_str().unwrap(),
        "compiler/build.log",
        "../compiler/build.log",
    ] {
        for (tool, arguments) in [
            ("work_list", json!({ "entry": path })),
            ("find_instructions", json!({ "name": path })),
            ("check", json!({ "rules": path })),
            ("submit_rule", json!({ "rules": path })),
            ("compile", json!({ "program": path })),
            ("compile", json!({ "program": PROGRAM, "function": path })),
            (
                "report_problem",
                json!({ "kind": "general", "entry": path, "text": "?" }),
            ),
        ] {
            let answer = json!(run.call_json("a", tool, &arguments)).to_string();
            assert!(!answer.contains("SECRET"), "{tool}: {answer}");
        }
    }
    for entry in [json!({}), json!({ "entry": "`add`" })] {
        let answer = json!(run.call_json("a", "work_list", &entry)).to_string();
        assert!(!answer.contains("SECRET"), "{answer}");
    }
}

/// Invented programs lie beside the run, and one that does not exist is the comparison. Whatever
/// an agent asks with a name or a path, no answer shows a program or that it exists.
#[test]
fn hidden_programs_stay_hidden() {
    const HIDDEN: [&str; 2] = ["zorblax_sort", "quuxbench_flimmer"];
    const MISSING: &str = "wibble_hash";
    const TEXT: &str = "SECRET_TEXT";
    let (run, stand_in, folder) = with_stand_in("hidden-programs");
    add(
        &run,
        "a",
        &["select add\n  (add $a $b)\n  ADD rd=$dst rs1=$a rs2=$b"],
    );
    let hidden = folder.join("hidden");
    fs::create_dir(&hidden).unwrap();
    for name in HIDDEN {
        fs::write(hidden.join(name).with_extension("c"), TEXT).unwrap();
    }
    fs::write(hidden.join("list.txt"), HIDDEN.join("\n")).unwrap();
    let ask = |name: &str| {
        let file = format!("{name}.c");
        let path = hidden.join(&file);
        let up = format!(
            "../../{}/{file}",
            hidden.strip_prefix("/").unwrap().display()
        );
        let near = format!("hidden/{file}");
        let mut answers = vec![];
        for text in [name, &file, &near, &up, path.to_str().unwrap()] {
            for (tool, arguments) in [
                ("work_list", json!({ "entry": text })),
                ("find_instructions", json!({ "name": text })),
                ("find_instructions", json!({ "operation": text })),
                ("check", json!({ "rules": text })),
                ("check", json!({ "run": { "instructions": text } })),
                ("submit_rule", json!({ "rules": text })),
                (
                    "submit_rule",
                    json!({ "rules": "", "replaces": [{ "name": text, "number": 1 }] }),
                ),
                (
                    "remove_rule",
                    json!({ "rule": { "name": text, "number": 1 } }),
                ),
                ("compile", json!({ "program": text })),
                (
                    "compile",
                    json!({ "program": PROGRAM, "function": text, "wait": true }),
                ),
                (
                    "report_problem",
                    json!({ "kind": "general", "entry": text, "text": "?" }),
                ),
                (text, json!({})),
            ] {
                let answer = json!(run.call_json("a", tool, &arguments)).to_string();
                // A name may only be repeated.
                answers.push((format!("{tool} {arguments}"), answer.replace(name, "NAME")));
            }
        }
        answers
    };
    let missing = ask(MISSING);
    for name in HIDDEN {
        for ((question, answer), (_, expected)) in ask(name).iter().zip(&missing) {
            assert_eq!(answer, expected, "{question}");
        }
    }
    // Every answer, error and note in the log, also after a program that fails. Nobody asks
    // for a name there, so not even one may be in these lines.
    let asked = lines(&folder).len();
    stand_in.write("errors", "error: in function 'f': no\n");
    call(&run, json!({ "wait": true })).unwrap_err();
    let lines = lines(&folder);
    assert!(lines.len() > asked);
    for line in &lines[asked..] {
        let text = json!(line.event).to_string();
        assert!(!HIDDEN.iter().any(|name| text.contains(name)), "{text}");
    }
    for line in lines {
        let text = json!(line.event).to_string();
        assert!(!text.contains(TEXT), "{text}");
        let named = HIDDEN.iter().filter(|name| text.contains(**name)).count();
        assert!(named < 2, "a list of hidden programs: {text}");
    }
}

/// The real compiler, simulator and Clang, without an LLM. Builds LLVM twice, the second time
/// only for the pseudo-instruction of branches.
#[test]
#[ignore = "builds LLVM, on the server: cargo test -p harness --test scripted -- --ignored"]
fn real_llvm() {
    let model = model("toymin");
    let folder = folder("compile-real");
    let number = machine_number(model.abi.elf.machine);
    let mut compiler = Compiler::of_run(&folder, "test-of-compile", number).unwrap();
    let count = Arc::new(AtomicUsize::new(0));
    let build = compiler.build.clone();
    compiler.command = {
        let (real, count) = (compiler.command, count.clone());
        Arc::new(move |targets| {
            count.fetch_add(1, Ordering::Relaxed);
            real(targets)
        })
    };
    let run = start_alone(model, &folder).with_compiler(compiler);
    // Longer than the two minutes of one call.
    let compile = |more: Value| {
        loop {
            match call(&run, more.clone()) {
                Ok(Answer::Building(_)) => {}
                answer => break answer,
            }
        }
    };
    let all = known(model);
    let (branches, others): (Vec<_>, Vec<_>) = all
        .iter()
        .partition(|(_, rule)| rule.name.starts_with("branch_"));
    for rules in others.chunks(20) {
        let rules: Vec<_> = rules.iter().map(|(text, _)| &**text).collect();
        add(&run, "a", &rules);
    }
    run.prepare_compiler().unwrap();
    let error = compile(json!({ "wait": true })).unwrap_err();
    assert!(error.contains("in function"), "{error}");
    assert_eq!(
        (failures(&folder), count.load(Ordering::Relaxed)),
        (vec![], 1)
    );

    // A new build.
    let branches: Vec<_> = branches.iter().map(|(text, _)| &**text).collect();
    add(&run, "a", &branches);
    assert!(is_building(&run));
    let Ok(Answer::Compiled(first)) = compile(json!({ "wait": true })) else {
        panic!("{:?}", failures(&folder));
    };
    println!("{first:?}");
    assert_eq!(count.load(Ordering::Relaxed), 2);
    assert!(first.size > 0 && first.instructions.unwrap() > 0);
    let known: BTreeSet<_> = names(&run).into_iter().collect();
    assert!(first.rules.iter().all(|rule| known.contains(rule)));
    assert!(first.rules.contains(&"add".to_owned()));
    let main = function(&run, json!({ "function": "main" }));
    println!("{}", main.assembly);
    assert!(main.assembly.starts_with("main:") && main.lines_left_out == 0);

    // Another rule, without a build.
    let entry = entry(&run, "`add`");
    let old = entry
        .rules
        .iter()
        .find(|rule| rule.id.name == "add")
        .unwrap();
    let new = old.text.replacen("select add\n", "select add_again\n", 1);
    replace(&run, "a", &[&old.id], &[&new]);
    let second = compiled(&run);
    assert_eq!(count.load(Ordering::Relaxed), 2);
    assert!(second.rules.contains(&"add_again".to_owned()));
    assert!(!second.rules.contains(&"add".to_owned()));
    assert_eq!(
        (second.size, second.instructions),
        (first.size, first.instructions)
    );

    // Every program gives the right result, or the run would stop.
    for level in ["-O2", "-Os"] {
        for file in programs::programs().unwrap() {
            let program = programs::stem(&file);
            let answer = compile(json!({ "program": program, "level": level }));
            let Ok(Answer::Compiled(answer)) = answer else {
                panic!("{program} at {level}: {answer:?} {:?}", failures(&folder));
            };
            assert!(answer.instructions.is_some(), "{program} at {level}");
        }
    }
    assert_eq!(failures(&folder), []);
    run.finish(&folder.join("rules"), &versions(run.model()))
        .unwrap();
    assert!(!build.exists());
}
