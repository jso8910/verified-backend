//! Tests where LLVM calculates constants and addresses in the stack frame, and how often.
use std::fs;

use ::rules::{Node, Operand, Rule, operation::Operation};
use model::TargetModel;

use crate::{
    codegen::fixture,
    passes::{self, LEVELS, run_programs},
    rules::{only_required, read},
    run, test_rules,
    tools::Tools,
};

/// A constant without a short instruction on any ISA, in both halves.
const LARGE: u32 = 0x1234_5679;

/// The machine code of a function of `constants.ll` after a pass, for this constant.
fn function(
    tools: &Tools,
    name: &str,
    (ty, value): (&str, &str),
    stop: &str,
    options: &[&str],
) -> String {
    let source = fs::read_to_string(fixture("constants.ll")).unwrap();
    let source = source.replace("@TYPE@", ty).replace("@VALUE@", value);
    let input = tools.write(&format!("constants-{name}.ll"), &source);
    let stop = format!("-stop-after={stop}");
    let own = ["-O2", "-verify-machineinstrs", &stop, "-o", "-"];
    let run = tools.llc(&[&own[..], options].concat(), &input);
    run.succeeded();
    let start = format!("\nname:            {name}\n");
    let (_, body) = run.output.split_once(&start).expect("is in the output");
    body.split("\n...").next().unwrap().to_owned()
}

/// Whether a rule for a constant or symbol loads a word near the code.
fn loads_word(rule: &Rule) -> bool {
    let operands = rule.steps().iter().flat_map(|step| &step.operands);
    matches!(rule.pattern, Node::Operation(Operation::Value, _)) && { operands }
        .any(|operand| matches!(operand, Operand::Pool(_)))
}

/// LLVM makes each constant at the start of the function. `Localizer` moves it into the loop
/// that needs it. A loaded one does not move, except if it is a floating-point number.
pub fn check_loops(isa: &str, model: &TargetModel, tools: &Tools) {
    let loads = read(isa, model).rules.iter().any(loads_word);
    let large = LARGE.to_string();
    // Only one half is large, and it can be either one.
    let wide = [u64::from(LARGE) << 32 | 5, 5 << 32 | u64::from(LARGE)];
    let wide = wide.map(|value| value.to_string());
    // 1.1 has no short instruction either. LLVM wants all bits of a `double`.
    let float = format!("{:#x}", f64::from(1.1_f32).to_bits());
    let rewritten = test_rules::REWRITTEN.to_string();
    let has_test_rules = isa == test_rules::ISA && !only_required();
    for (ty, value, is_loaded) in [
        ("i32", "5", false),
        ("i64", "5", false),
        ("i32", &*large, loads),
        ("i64", &*wide[0], loads),
        ("i64", &*wide[1], loads),
        ("float", &*float, false),
        ("double", "1.1", false),
        ("ptr", "@variable", loads),
        // The first rule that fits is another one than what the compiler uses.
        ("i32", &*rewritten, loads && !has_test_rules),
    ] {
        let body = function(tools, "in_loop", (ty, value), "localizer", &[]);
        // The one at the start stays, without a use, until a later pass deletes it.
        let (_, inside) = body.split_once("\n  bb.2").expect("a loop");
        let inside = inside.split("\n  bb.").next().unwrap();
        let operations = [" G_CONSTANT ", " G_FCONSTANT ", " G_GLOBAL_VALUE "];
        let moved = operations.iter().any(|name| inside.contains(name));
        assert_eq!(moved, !is_loaded, "{ty} {value}\n{body}");
    }
    println!("constants are in the loop that needs them, except loaded whole numbers: {loads}");
}

/// Whether the function keeps its value in a register for both calls. Each call changes the
/// register of its argument, so LLVM has to copy the value or calculate it again.
fn keeps(body: &str) -> bool {
    body.contains(" COPY ") || body.contains(" P_FRAME_LOAD32 ")
}

/// A constant is calculated again for the second call, and so is an address. But not if that
/// changes flags.
pub fn check_again(isa: &str, model: &TargetModel, tools: &Tools) {
    let body = |name, value: &str, options: &[&str]| {
        function(tools, name, ("i32", value), "virtregrewriter", options)
    };
    let rules = read(isa, model).rules;
    // On toymixed, a copy is smaller than each constant, so a free register is better.
    let of = |root| {
        let single = rules.iter().filter(|rule| rule.steps().len() == 1);
        single.filter(move |rule| matches!(rule.pattern, Node::Operation(r, _) if r == root))
    };
    let bytes = |rule: &Rule| rule.bytes(model);
    let is_cheap = of(Operation::Value).map(bytes).min() <= of(Operation::Copy).map(bytes).min();
    // Each ISA makes at least one of these with a single instruction.
    let values = ["5", "65536"].map(|value| (value, body("repeated", value, &[])));
    let again = values.iter().find(|(_, body)| !keeps(body));
    assert_eq!(again.is_some(), is_cheap, "{}", values[0].1);
    let value = again.map_or("5", |(value, _)| value);
    for rule in rules.iter().filter(|rule| rule.name.ends_with("_flagged")) {
        let prefer = format!("-{}-test-preferred-rule={}", model.names.triple, rule.name);
        let body = body("repeated", value, &[&prefer]);
        assert!(keeps(&body), "{}:\n{body}", rule.name);
        println!("`{}` changes flags, and is not repeated", rule.name);
    }

    // The generator answers this, also for rewrites. Its own test knows the answers.
    let again = emit::additions_change_nothing_else(model, &rules);
    let body = body("repeated_address", value, &[]);
    assert_eq!(keeps(&body), !again, "{body}");
    println!("calculated again: {value}: {is_cheap}, an address: {again}");
}

/// `Localizer` puts a constant between the copies of arguments to their registers. A rule
/// that writes it to the register of the first one must not apply there.
pub fn check_arguments(isa: &str, model: &TargetModel, tools: &Tools) {
    let Some(prefer) = prefer_argument(isa, model) else {
        return;
    };
    let source = fs::read_to_string(fixture("constant_argument.ll")).unwrap();
    let library = run::library(tools);
    let arguments = ["-O2", "-verify-machineinstrs", &prefer];
    let program = run::compile(tools, "constant_argument.ll", &source, &arguments, &library);
    let found = run::call(
        &program,
        &mut program.caller(),
        "call_with_constant",
        &[1, 200, 3],
    );
    assert_eq!(found[0], (200 - 77) ^ 3);
}

/// The option for a rule that only one compiler has.
fn prefer_argument(isa: &str, model: &TargetModel) -> Option<String> {
    if isa != test_rules::ISA || only_required() {
        println!("only the compiler of {} has such a rule", test_rules::ISA);
        return None;
    }
    let rule = test_rules::TO_ARGUMENT;
    Some(format!(
        "-{}-test-preferred-rule={rule}",
        model.names.triple
    ))
}

/// The same, just after the selector. So this shows its mistake itself, and not a library
/// function that no longer compiles.
pub fn check_selected_arguments(isa: &str, model: &TargetModel, tools: &Tools) {
    let Some(prefer) = prefer_argument(isa, model) else {
        return;
    };
    let options = ["-O2", "-stop-after=instruction-select", &prefer, "-o", "-"];
    let run = tools.llc(&options, &fixture("constant_argument.ll"));
    run.succeeded();
    let start = "\nname:            call_with_constant\n";
    let (_, body) = run.output.split_once(start).expect("is in the output");
    let body = body.split("\n...").next().unwrap();
    let lines = body.lines();
    let writes = lines.filter(|line| line.trim().starts_with("$r_r0 = "));
    // One is the argument, and one the result.
    assert_eq!(writes.count(), 2, "{body}");
}

/// Programs that need many constants and frame addresses at once, also with few registers and
/// with each rule that changes flags while it calculates, copies or adds.
pub fn check_programs(isa: &str, model: &TargetModel, tools: &Tools) {
    let own = |option: &str| format!("-{}-{option}", model.names.triple);
    let mut variants = vec![
        ("usual".to_owned(), None),
        ("few".into(), Some(own("test-registers=6"))),
        ("large-frame".into(), Some(own("test-frame-bytes=5000"))),
        ("basic".into(), Some("-regalloc=basic".into())),
    ];
    for rule in read(isa, model).rules {
        let starts = ["constant", "copy", "add"];
        let can_repeat = starts.iter().any(|start| rule.name.starts_with(start));
        if can_repeat && !rule.changes(model).is_empty() {
            let option = own(&format!("test-preferred-rule={}", rule.name));
            variants.push((rule.name, Some(option)));
        }
    }
    let file = passes::source("repeated_constants.c");
    let programs = variants.into_iter().map(|(name, option)| {
        let options = option.into_iter().flat_map(|o| ["-mllvm".into(), o]);
        let name = format!("repeated-constants-{name}");
        (name, vec![file.clone()], options.collect())
    });
    let programs: Vec<_> = programs.collect();
    println!("{} variants", programs.len());
    let levels = ["-O1", "-O2", "-Os"];
    run_programs(
        (isa, model, tools),
        "repeated-constants",
        &levels,
        &programs,
    );
}

/// An address in the frame is right wherever it is calculated, also inside of a call and
/// after the stack pointer has moved.
pub fn check_addresses(isa: &str, model: &TargetModel, tools: &Tools) {
    let file = passes::source("frame_addresses.c");
    let programs = [
        ("usual", vec![]),
        ("pointer", vec!["-fno-omit-frame-pointer"]),
    ];
    let programs = programs.map(|(name, options)| {
        let options = options.into_iter().map(String::from).collect();
        (
            format!("frame-addresses-{name}"),
            vec![file.clone()],
            options,
        )
    });
    let levels = [&["-O0"], &LEVELS[..]].concat();
    run_programs((isa, model, tools), "frame-addresses", &levels, &programs);
}
