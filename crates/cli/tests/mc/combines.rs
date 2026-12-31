//! The passes that apply combining rules: how many steps they make in each function,
//! and when that ends.
use std::{fs, path::Path};

use ::rules::{Action, Node, number::Constants};
use model::TargetModel;
use programs::{programs, stem};

use crate::{
    rules,
    run::{self, Test, compile_c, expected_output, run_all},
    test_rules,
    tools::{ElfFile, Excuse, Tools},
};

/// Both write the same operations better, so no number of steps may make a program wrong.
const PASSES: [&str; 2] = ["PreLegalizer", "PostLegalizer"];

/// The option that limits the steps of a pass, for Clang.
fn limit(model: &TargetModel, pass: &str, steps: u32) -> [String; 2] {
    let triple = &model.names.triple;
    [
        "-mllvm".into(),
        format!("-{triple}-test-{pass}-steps={steps}"),
    ]
}

fn with_level(options: &[String]) -> Vec<&str> {
    let options = options.iter().map(String::as_str);
    ["-O2"].into_iter().chain(options).collect()
}

/// Selection refuses copies of undefined vectors that nobody uses. Normally the pass before
/// the legalizer removes them all, but each can need a step. So they stay if the limit comes
/// before all such copies are gone. In these programs, only 0 steps are too few.
fn known_error(program: &str, steps: u32) -> Option<Excuse> {
    (program == "volatile_structs" && steps == 0).then(|| Excuse {
        why: "a copy of an undefined vector stays".into(),
        errors: vec!["in function 'fill_floats_5': this operation is not supported".into()],
    })
}

/// Compiles the C programs with few steps in each function, and compares what they
/// print. Reaching the limit must be an error if a test asks for that.
pub fn check_steps(isa: &str, model: &TargetModel, tools: &Tools) {
    let files = programs().unwrap();
    let expected = expected_output(tools, "steps-", &files);
    let mut tests = vec![];
    for steps in [0, 1, 5] {
        let limits = PASSES.map(|pass| limit(model, pass, steps)).concat();
        let options = with_level(&limits);
        let objects = compile_c(tools, &format!("steps-{steps}-"), &files, &options);
        for ((file, objects), expected) in files.iter().zip(objects).zip(&expected) {
            tests.push(Test {
                excuse: known_error(stem(file), steps),
                name: format!("{}-{steps}-steps", stem(file)),
                objects: objects.map(|object| vec![object]),
                expected: Some(expected.clone()),
                options: &[],
                is_large: false,
                note: String::new(),
            });
        }
    }
    run_all(isa, model, tools, "steps", &tests);
    check_limits(model, tools);
}

/// Checks that each option has an effect, and the error.
fn check_limits(model: &TargetModel, tools: &Tools) {
    let files = programs().unwrap();
    let file = files.iter().position(|file| stem(file) == "combining");
    let file = file.expect("a program");
    let compile = |name: &str, options: &[String]| {
        let options = with_level(options);
        let prefix = format!("limit-{name}-");
        let object = compile_c(tools, &prefix, &files[file..=file], &options).remove(0);
        object.map(|object| fs::read(object).unwrap())
    };
    let normal = compile("normal", &[]).unwrap();
    for pass in PASSES {
        let error = format!("-{}-test-{pass}-steps-error", model.names.triple);
        let failing = |steps| {
            [
                &limit(model, pass, steps)[..],
                &["-mllvm".into(), error.clone()],
            ]
            .concat()
        };
        // Without a limit there is nothing to reach.
        let only_error = ["-mllvm".to_owned(), error.clone()];
        assert!(
            compile("only-error", &only_error).unwrap() == normal,
            "{pass}"
        );
        assert!(
            compile("many", &failing(1_000_000)).unwrap() == normal,
            "{pass}"
        );
        let few = compile("few", &limit(model, pass, 1)).unwrap();
        assert!(few != normal, "one step of the {pass} combiner is enough");
        for steps in [0, 1, 5] {
            let errors = compile("error", &failing(steps)).unwrap_err();
            let message = format!("the {pass} combiner reached its limit of {steps} steps");
            assert!(errors.contains(&message), "no {message:?} in {errors}");
            let named = errors.matches(" by LLVM's rule ").count();
            assert_eq!(named, steps as usize, "{errors}");
        }

        // The error names the last 8 steps, so one more step replaces the oldest one.
        let [before, after] = [8, 9].map(|steps| {
            let errors = compile("error", &failing(steps)).unwrap_err();
            last_steps(&errors)
        });
        assert_eq!([before.len(), after.len()], [8, 8], "{pass}");
        assert_eq!(before[1..], after[..7], "{pass}");
        assert_ne!(
            before, after,
            "{pass}: equal steps cannot show which are named"
        );
    }
    check_rule_number(model, tools);
}

/// The steps that the error at the limit names.
fn last_steps(errors: &str) -> Vec<String> {
    let (_, steps) = errors.split_once("The last rules were: ").expect(errors);
    let (steps, _) = steps.split_once(".\n").expect(errors);
    steps.split(", ").map(str::to_owned).collect()
}

/// Checks the number of a rule in the error, without a copy of LLVM's list: if the rule
/// with this number is switched off, the step must not happen.
fn check_rule_number(model: &TargetModel, tools: &Tools) {
    let triple = &model.names.triple;
    let function = "define i32 @times_eight(i32 %x) {\n  %a = mul i32 %x, 8\n  ret i32 %a\n}\n";
    let input = tools.write("times-eight.ll", function);

    let limit = format!("-{triple}-test-PreLegalizer-steps");
    let options = ["-O2", &format!("{limit}=1"), &format!("{limit}-error")];
    let run = tools.try_llc(&[&options[..], &["-o", "-"]].concat(), &input);
    let errors = run.map_or_else(|error| error, |run| run.errors);
    let steps = last_steps(&errors);
    let number = steps[0].strip_prefix("G_MUL by LLVM's rule ");
    let number = number.expect(&errors);

    let stop = format!("-stop-after={triple}-PreLegalizer-combiner");
    let without = format!("-{triple}prelegalizercombiner-disable-rule={number}");
    for (options, operation) in [(vec![], "G_SHL"), (vec![without.as_str()], "G_MUL")] {
        let run = tools.llc(&[&options[..], &["-O2", &stop, "-o", "-"]].concat(), &input);
        run.succeeded();
        let found = ["G_SHL", "G_MUL"].map(|name| run.output.contains(name));
        let expected = ["G_SHL", "G_MUL"].map(|name| name == operation);
        assert_eq!(found, expected, "{options:?}: {}", run.output);
    }
}

/// LLVM moves two shifts by constants through an `xor` in between and adds their
/// amounts. For shifts that saturate this is wrong, so our compiler must not do it.
/// See docs/decisions.md, "A wrong combining rule in LLVM".
pub fn check_saturating_shifts(model: &TargetModel, tools: &Tools) {
    let unsigned = |a: u32| a.saturating_mul(2);
    let signed = |a: u32| (a as i32).saturating_mul(2) as u32;
    let normal = |a: u32| a << 1;
    let shifts: [(&str, &str, fn(u32) -> u32); 3] = [
        (
            "unsigned",
            "call i32 @llvm.ushl.sat.i32(i32 VALUE, i32 1)",
            unsigned,
        ),
        (
            "signed",
            "call i32 @llvm.sshl.sat.i32(i32 VALUE, i32 1)",
            signed,
        ),
        ("normal", "shl i32 VALUE, 1", normal),
    ];
    let functions = shifts.map(|(name, shift, _)| {
        let [first, second] = ["%x", "%b"].map(|value| shift.replace("VALUE", value));
        format!(
            "define i32 @{name}(i32 %x, i32 %y) {{\n  %a = {first}\n  %b = xor i32 %a, %y\n  \
             %c = {second}\n  ret i32 %c\n}}\n"
        )
    });

    // Only the normal shift gets the sum of both amounts.
    for (function, (name, ..)) in functions.iter().zip(&shifts) {
        let input = tools.write(&format!("shifts-{name}.ll"), function);
        for pass in PASSES {
            let stop = format!("-stop-after={}-{pass}-combiner", model.names.triple);
            let run = tools.llc(&["-O2", &stop, "-o", "-"], &input);
            run.succeeded();
            let is_combined = run.output.contains("G_CONSTANT i32 2\n");
            assert_eq!(is_combined, *name == "normal", "{pass}: {}", run.output);
        }
    }

    let library = run::library(tools);
    for level in ["-O0", "-O2"] {
        let file = format!("shifts{level}.ll");
        let arguments = [level, "-verify-machineinstrs"];
        let program = run::compile(tools, &file, &functions.concat(), &arguments, &library);
        let mut caller = program.caller();
        for (name, _, shift) in shifts {
            // With the first pair, the wrong rule changes the result of both that saturate.
            for [x, y] in [[1 << 30, (1 << 31) + 1], [3, 5], [u32::MAX, 1 << 30]] {
                let found = run::call(&program, &mut caller, name, &[x, y])[0];
                let expected = shift(shift(x) ^ y);
                assert_eq!(found, expected, "{level}: {name}({x:#x}, {y:#x})");
            }
        }
    }
}

/// Hundreds of steps for a few operations mean that rules lead back to each other.
const MANY_STEPS: u32 = 300;

/// The options with which the compiler applies these `combine` rules.
fn apply(model: &TargetModel, rules: &[&str], steps: u32) -> Vec<String> {
    let triple = &model.names.triple;
    // Nothing compares costs yet, so some rules never end without a limit.
    let mut options = vec![format!("-{triple}-test-PostLegalizer-steps={steps}")];
    if !rules.is_empty() {
        options.push(format!("-{triple}-test-combines={}", rules.join(",")));
    }
    options
}

/// The program after the pass that applies `combine` rules.
fn after_pass(model: &TargetModel, tools: &Tools, input: &Path, options: &[String]) -> String {
    let stop = format!("-stop-after={}-PostLegalizer-combiner", model.names.triple);
    let options = options.iter().map(String::as_str);
    let options: Vec<_> = ["-O2", &stop, "-o", "-"]
        .into_iter()
        .chain(options)
        .collect();
    let run = tools.llc(&options, input);
    run.succeeded();
    run.output
}

/// A function of LLVM IR with three numbers, and what it returns.
struct Function {
    body: &'static str,
    /// The `combine` rules to apply.
    rules: &'static [&'static str],
    result: fn(u32, u32, u32) -> u32,
}

/// Whether the wrong rules of [`test_rules`] change exactly the results that they should.
/// The rules calculate something else than the function, so each result shows whether a rule
/// applied, and with which values.
const FUNCTIONS: &[(&str, Function)] = &[
    (
        "order",
        Function {
            body: "%x = xor i32 %a, %b\n %r = sub i32 %x, %c\n ret i32 %r",
            rules: &["wrong_order"],
            result: |a, b, c| (a ^ c).wrapping_add(b),
        },
    ),
    // Without the name of a rule, none applies.
    (
        "no_rule",
        Function {
            body: "%x = xor i32 %a, %b\n %r = sub i32 %x, %c\n ret i32 %r",
            rules: &[],
            result: |a, b, c| (a ^ b).wrapping_sub(c),
        },
    ),
    // The inner value has another use, so it stays.
    (
        "inner_use",
        Function {
            body: "%x = xor i32 %a, %b\n %s = sub i32 %x, %c\n %h = lshr i32 %x, 3\n \
               %r = or i32 %s, %h\n ret i32 %r",
            rules: &["wrong_order"],
            result: |a, b, c| (a ^ c).wrapping_add(b) | (a ^ b) >> 3,
        },
    ),
    (
        "other_block",
        Function {
            body: "%x = xor i32 %a, %b\n %t = icmp eq i32 %c, 0\n \
               br i1 %t, label %zero, label %rest\n\
               zero:\n ret i32 %a\n\
               rest:\n %r = sub i32 %x, %c\n ret i32 %r",
            rules: &["wrong_order"],
            result: |a, b, c| if c == 0 { a } else { (a ^ c).wrapping_add(b) },
        },
    ),
    (
        "twice",
        Function {
            body: "%x = xor i32 %a, %b\n %r = add i32 %x, %a\n ret i32 %r",
            rules: &["wrong_twice"],
            result: |a, b, _| a.wrapping_sub(b),
        },
    ),
    (
        "twice_swapped_inside",
        Function {
            body: "%x = xor i32 %b, %a\n %r = add i32 %x, %a\n ret i32 %r",
            rules: &["wrong_twice"],
            result: |a, b, _| a.wrapping_sub(b),
        },
    ),
    (
        "twice_swapped",
        Function {
            body: "%x = xor i32 %b, %a\n %r = add i32 %a, %x\n ret i32 %r",
            rules: &["wrong_twice"],
            result: |a, b, _| a.wrapping_sub(b),
        },
    ),
    // These are not the same register.
    (
        "not_twice",
        Function {
            body: "%x = xor i32 %a, %b\n %r = add i32 %x, %c\n ret i32 %r",
            rules: &["wrong_twice"],
            result: |a, b, c| (a ^ b).wrapping_add(c),
        },
    ),
    (
        "offset",
        Function {
            body: "%r = add i32 %a, 8\n ret i32 %r",
            rules: &["wrong_offset"],
            result: |a, _, _| a.wrapping_add(12),
        },
    ),
    // The calculation of a pointer is the same operation for rules.
    (
        "offset_of_pointer",
        Function {
            body: "%p = inttoptr i32 %a to ptr\n %q = getelementptr i8, ptr %p, i32 8\n \
               %r = ptrtoint ptr %q to i32\n ret i32 %r",
            rules: &["wrong_offset"],
            result: |a, _, _| a.wrapping_add(12),
        },
    ),
    (
        "base_of_pointer",
        Function {
            body: "%p = inttoptr i32 %a to ptr\n %q = getelementptr i8, ptr %p, i32 8\n \
               %i = ptrtoint ptr %q to i32\n %r = xor i32 %i, %b\n ret i32 %r",
            rules: &["wrong_base"],
            result: |a, b, _| a ^ b,
        },
    ),
    // A whole stack address is one value, so no rule sees the addition in it. Otherwise
    // the function would return another difference.
    (
        "stack_address",
        Function {
            body: "%m = alloca [4 x i32]\n %q = getelementptr i8, ptr %m, i32 8\n \
                   %r = call i32 @difference(ptr %m, ptr %q)\n ret i32 %r\n}\n\n\
                   define i32 @difference(ptr %p, ptr %q) {\n \
                   %i = ptrtoint ptr %p to i32\n %j = ptrtoint ptr %q to i32\n \
                   %r = sub i32 %j, %i\n ret i32 %r",
            rules: &["wrong_offset"],
            result: |_, _, _| 8,
        },
    ),
    // LLVM may choose any number for an undefined value, and another one for each use.
    // `select` does not choose it here, so the result is defined. Without `G_FREEZE`, it
    // would be wrong, because `other_shift` changes only one use.
    (
        "unchosen_shift",
        Function {
            body: "%s = shl i32 %a, 1\n %u = shl i32 %a, %c\n %t = icmp ne i32 %b, 0\n \
               %r = select i1 %t, i32 %s, i32 %u\n ret i32 %r",
            rules: &["other_shift", "select_to_mask"],
            result: |a, b, c| match b {
                0 => a.checked_shl(c).unwrap_or(0),
                _ => a << 1,
            },
        },
    ),
    (
        "unchosen_undefined",
        Function {
            body: "%u = shl i32 undef, %c\n %t = icmp ne i32 %b, 0\n \
               %r = select i1 %t, i32 %a, i32 %u\n %z = select i1 %t, i32 %r, i32 7\n \
               ret i32 %z",
            rules: &["other_shift", "select_to_mask"],
            result: |a, b, _| if b == 0 { 7 } else { a },
        },
    ),
    // These never end without a limit.
    (
        "circle",
        Function {
            body: "%r = xor i32 %a, %b\n ret i32 %r",
            rules: &["circle_forth", "circle_back"],
            result: |a, b, _| a ^ b,
        },
    ),
    (
        "growing",
        Function {
            body: "%r = and i32 %a, %b\n ret i32 %r",
            rules: &["growing"],
            result: |a, b, _| a & b,
        },
    ),
    (
        "against_llvm",
        Function {
            body: "%r = sub i32 %a, 5\n ret i32 %r",
            rules: &["against_llvm"],
            result: |a, _, _| a.wrapping_sub(5),
        },
    ),
];

/// Applies the `combine` rules of [`test_rules`], most of which are wrong, and compares the
/// results of functions with what these rules make of them.
pub fn check_applied(isa: &str, model: &TargetModel, tools: &Tools) {
    if !rules::has_test_rules(isa) {
        println!("only {} has `combine` rules", test_rules::ISA);
        return;
    }
    let library = run::library(tools);
    let mut failures = vec![];
    for (name, function) in FUNCTIONS {
        let source = format!(
            "define i32 @{name}(i32 %a, i32 %b, i32 %c) {{\n {}\n}}\n",
            function.body
        );
        let rules = apply(model, function.rules, MANY_STEPS);
        let options = ["-O2", "-verify-machineinstrs"].into_iter();
        let options: Vec<_> = options.chain(rules.iter().map(String::as_str)).collect();
        let program = run::compile(tools, &format!("{name}.ll"), &source, &options, &library);
        let mut caller = program.caller();
        for [a, b, c] in [
            [100, 7, 3],
            [0x8765_4321, 0, 40],
            [12, 1, 40],
            [u32::MAX, 5, 0],
        ] {
            let found = run::call(&program, &mut caller, name, &[a, b, c])[0];
            // Only the shifted value that is not chosen can be undefined.
            if *name == "unchosen_shift" && b == 0 && c >= 32 {
                continue;
            }
            let expected = (function.result)(a, b, c);
            if found != expected {
                failures.push(format!(
                    "{name}({a:#x}, {b:#x}, {c:#x}) = {found:#x}, not {expected:#x}"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    check_freezes(model, tools);
    check_ends(model, tools);
    check_saturating(model, tools);
    check_without_effect(model, tools);
}

/// Each value that must have one number for all uses gets one `G_FREEZE`, and nothing
/// else does.
fn check_freezes(model: &TargetModel, tools: &Tools) {
    let select = |a: &str, b: &str| {
        format!("%t = icmp ne i32 %c, 0\n %r = select i1 %t, i32 {a}, i32 {b}\n ret i32 %r")
    };
    let order = "%x = xor i32 %a, %b\n %r = sub i32 %x, %c\n ret i32 %r".to_owned();
    let twice = "%x = xor i32 %a, %b\n %r = and i32 %x, %c\n ret i32 %r".to_owned();
    for (name, body, rule, steps, expected) in [
        // Also the condition, which has a register too.
        ("select", select("%a", "%b"), "select_to_mask", 1, 3),
        (
            "select_undefined",
            select("%a", "undef"),
            "select_to_mask",
            1,
            3,
        ),
        ("select_constant", select("%a", "7"), "select_to_mask", 1, 2),
        ("each_once", order, "wrong_order", 1, 0),
        ("one_twice", twice, "growing", 1, 1),
    ] {
        let source = format!("define i32 @{name}(i32 %a, i32 %b, i32 %c) {{\n {body}\n}}\n");
        let input = tools.write(&format!("freeze-{name}.ll"), &source);
        let options = apply(model, &[rule], steps);
        let output = after_pass(model, tools, &input, &options);
        assert_eq!(
            output.matches("G_FREEZE").count(),
            expected,
            "{name}: {output}"
        );
    }
}

/// Rules that lead back to each other, also together with LLVM's, reach the limit, and the
/// error names the last ones.
fn check_ends(model: &TargetModel, tools: &Tools) {
    for (name, named) in [
        (
            "circle",
            &[
                "G_XOR by the rule circle_forth",
                "G_SUB by the rule circle_back",
            ][..],
        ),
        ("growing", &["G_AND by the rule growing"]),
        (
            "against_llvm",
            &["G_ADD by the rule against_llvm", "G_SUB by LLVM's rule "],
        ),
    ] {
        let (_, function) = FUNCTIONS.iter().find(|(other, _)| *other == name).unwrap();
        let source = format!(
            "define i32 @{name}(i32 %a, i32 %b, i32 %c) {{\n {}\n}}\n",
            function.body
        );
        let input = tools.write(&format!("ends-{name}.ll"), &source);
        let mut options = apply(model, function.rules, MANY_STEPS);
        options.push(format!(
            "-{}-test-PostLegalizer-steps-error",
            model.names.triple
        ));
        let options = options.iter().map(String::as_str);
        let options: Vec<_> = ["-O2", "-o", "-"].into_iter().chain(options).collect();
        let Err(error) = tools.try_llc(&options, &input) else {
            panic!("{name} ends")
        };
        let error = error.to_string();
        let limit = format!("reached its limit of {MANY_STEPS} steps");
        assert!(error.contains(&limit), "{error}");
        for rule in named {
            assert!(error.contains(rule), "no {rule:?} in {error}");
        }
        // The names of 8 steps, although there were many more.
        let steps = error.matches(" by the rule ").count();
        assert_eq!(
            steps + error.matches(" by LLVM's rule ").count(),
            8,
            "{error}"
        );
    }
}

/// No rule of LLVM's applies to a shift that saturates, also after the legalizer, but ours
/// do. The legalizer of most ISAs leaves no such shift, so this begins right after it.
fn check_saturating(model: &TargetModel, tools: &Tools) {
    // Without the exception, one of LLVM's rules makes one shift of both.
    let source = |second: u32| {
        format!(
            "---\nname: shifts\nlegalized: true\ntracksRegLiveness: true\nbody: |\n  bb.0:\n    \
             %x:_(s32) = IMPLICIT_DEF\n    %p:_(p0) = IMPLICIT_DEF\n    \
             %one:_(s32) = G_CONSTANT i32 1\n    %two:_(s32) = G_CONSTANT i32 {second}\n    \
             %a:_(s32) = G_USHLSAT %x, %one\n    %c:_(s32) = G_USHLSAT %a, %two\n    \
             G_STORE %c(s32), %p(p0) :: (store (s32))\n...\n"
        )
    };
    let pass = format!("-run-pass={}-PostLegalizer-combiner", model.names.triple);
    for (second, expected) in [(1, 2), (0, 1)] {
        let input = tools.write(&format!("saturating-{second}.mir"), &source(second));
        let rules = apply(model, &["saturating_by_0"], MANY_STEPS);
        let options = [&*pass, "-o", "-"].into_iter();
        let options: Vec<_> = options.chain(rules.iter().map(String::as_str)).collect();
        let run = tools.llc(&options, &input);
        run.succeeded();
        let shifts = run.output.matches("G_USHLSAT").count();
        assert_eq!(shifts, expected, "{}", run.output);
    }
}

/// Nothing changes without optimization, and information for a debugger changes no code.
fn check_without_effect(model: &TargetModel, tools: &Tools) {
    let source = "unsigned f(unsigned a, unsigned b, unsigned c) {\n  \
                  unsigned x = a ^ b;\n  return c ? x - c : b;\n}\n";
    let file = [tools.write("effect.c", source)];
    let rules = apply(
        model,
        &["wrong_order", "wrong_offset", "select_to_mask"],
        MANY_STEPS,
    );
    let rules = rules.iter().flat_map(|rule| ["-mllvm", rule]);
    let rules: Vec<_> = rules.collect();
    let code = |name: &str, options: &[&str]| {
        // Otherwise `.text` is empty.
        let options = [options, &["-fno-function-sections"]].concat();
        let object = compile_c(tools, &format!("effect-{name}-"), &file, &options).remove(0);
        ElfFile::read(&object.unwrap()).unwrap().text
    };
    let with = |options: &[&'static str]| [options, &rules].concat();
    assert!(code("O0", &["-O0"]) == code("O0-rules", &with(&["-O0"])));
    let optimized = code("O2-rules", &with(&["-O2"]));
    assert!(code("O2", &["-O2"]) != optimized);
    assert!(code("O2-g-rules", &with(&["-O2", "-g"])) == optimized);
}

/// The compiler calculates the numbers of `combine` rules, and their conditions, like
/// `crates/rules`.
pub fn check_numbers(isa: &str, model: &TargetModel, tools: &Tools) {
    if !rules::has_test_rules(isa) {
        println!("only {} has `combine` rules", test_rules::ISA);
        return;
    }
    let numbers = [
        1,
        2,
        5,
        6,
        7,
        31,
        32,
        63,
        64,
        255,
        256,
        0x7fff_fffd,
        0x7fff_fffe,
        0x7fff_ffff,
        -0x8000_0000,
        -0x7fff_ffff,
        -256,
        -65,
        -64,
        -33,
        -2,
    ];
    let library = run::library(tools);
    let argument = 0x1234_5678;
    let rules = test_rules::combines(model).into_iter();
    for rule in rules.filter(|rule| rule.name.starts_with(test_rules::NUMBER)) {
        let functions = numbers.iter().enumerate().map(|(index, number)| {
            format!(
                "define i32 @f{index}(i32 %a) {{\n %r = xor i32 %a, {number}\n ret i32 %r\n}}\n"
            )
        });
        let option = apply(model, &[&rule.name], MANY_STEPS);
        let options = ["-O2", "-verify-machineinstrs", &option[0], &option[1]];
        let name = format!("{}.ll", rule.name);
        let source = functions.collect::<String>();
        let program = run::compile(tools, &name, &source, &options, &library);
        let mut caller = program.caller();
        let mut applied = 0;
        for (index, number) in numbers.into_iter().enumerate() {
            let constants = Constants::from([("c".into(), number)]);
            let expected = match rule.applies(model, &constants).unwrap() {
                false => argument ^ number as u32,
                true => {
                    applied += 1;
                    let Action::Combine(Node::Number(result)) = &rule.action else {
                        panic!("{} has no number", rule.name)
                    };
                    result.evaluate(&constants).unwrap() as u32
                }
            };
            let found = run::call(&program, &mut caller, &format!("f{index}"), &[argument])[0];
            assert_eq!(found, expected, "{} with {number}", rule.name);
        }
        assert!(0 < applied && applied < numbers.len(), "{}", rule.name);
    }
}
