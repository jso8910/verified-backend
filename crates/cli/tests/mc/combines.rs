//! The passes that apply combining rules: how many steps they make in each function,
//! and when that ends.
use std::{
    borrow::Borrow,
    collections::{BTreeMap, HashMap},
    fmt::Write,
    fs,
    path::Path,
    time::Duration,
};

use ::rules::{Action, Node, number::Constants};
use model::TargetModel;
use programs::suites::lists::Excuse;
use programs::{programs, stem};
use rand::{RngExt, SeedableRng, rngs::StdRng, seq::IndexedRandom};

use crate::{
    rules::{self, RuleNumbers},
    run::{self, Test, compile_c, expected_output, library_files, run_all},
    select::{self, Body},
    test_rules,
    tools::{ElfFile, Run, Tools},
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
            // The names of our rules mean 32 bits, as after the legalizer.
            let has_expression = pass == "PostLegalizer" && steps > 0;
            assert_eq!(
                last_expression(&errors).is_some(),
                has_expression,
                "{errors}"
            );
            // The harness turns on only the error of our pass, and never with a limit of 0,
            // where no rule can have undone another one.
            check_harness(&errors, has_expression);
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
    check_library(model, tools);
    check_rule_number(model, tools);
}

/// The harness must know the limit for the functions that programs can call too.
fn check_library(model: &TargetModel, tools: &Tools) {
    let pass = "PostLegalizer";
    let error = format!("-{}-test-{pass}-steps-error", model.names.triple);
    let options = [&limit(model, pass, 1)[..], &["-mllvm".into(), error]].concat();
    let objects = compile_c(
        tools,
        "limit-library-",
        &library_files(),
        &with_level(&options),
    );
    let errors: Vec<_> = objects.into_iter().filter_map(Result::err).collect();
    assert!(!errors.is_empty(), "one step is enough for each function");
    for errors in errors {
        check_harness(&errors, true);
    }
}

/// The steps that the error at the limit names.
fn last_steps(errors: &str) -> Vec<String> {
    let (_, steps) = errors.split_once("The last rules were: ").expect(errors);
    let (steps, _) = steps.split_once(".\n").expect(errors);
    steps.split(", ").map(str::to_owned).collect()
}

/// The harness must know the error, or it takes a limit that a submission reaches for a
/// mistake of the tool.
fn check_harness(errors: &str, is_known: bool) {
    let shown = harness::step_limit(errors);
    assert_eq!(shown.is_some(), is_known, "{errors}");
    if let (Some(shown), Some(expression)) = (shown, last_expression(errors)) {
        assert!(shown.contains(&format!("`{expression}`")), "{shown}");
    }
}

/// The expression on the line after them.
fn last_expression(errors: &str) -> Option<&str> {
    let (_, rest) = errors.split_once("The last rules were: ").expect(errors);
    let line = rest.lines().nth(1).expect(errors);
    line.strip_prefix("The last rule changed: ")?
        .strip_suffix('.')
}

/// The error at the limit says what the last rule changed, as it was before.
fn check_expression(model: &TargetModel, tools: &Tools) {
    for (name, rule, body, expected) in [
        (
            "nested",
            "smaller",
            "%s = shl i32 %a, 3\n %t = or i32 %s, %b\n %x = xor i32 %t, 1000\n ret i32 %x",
            "(xor (or (shl %0 3) %1) 1000)",
        ),
        // The operation of `%0` is too deep.
        (
            "deep",
            "smaller",
            "%m = and i32 %a, %b\n %n = or i32 %m, %c\n %o = sub i32 %n, %b\n \
             %p = or i32 %o, %c\n %q = sub i32 %p, %b\n %x = xor i32 %q, 1000\n ret i32 %x",
            "(xor (sub (or (sub (or %3 %2) %1) %2) %1) 1000)",
        ),
        (
            "negative",
            "wrong_load",
            "%i = sub i32 %a, 4\n %p = inttoptr i32 %i to ptr\n \
             %q = getelementptr i8, ptr %p, i32 %b\n %u = getelementptr i8, ptr %q, i32 4\n \
             %x = load i32, ptr %u\n ret i32 %x",
            "(load32 (add (add (add %0 -4) %1) 4))",
        ),
        (
            "branch",
            "wrong_branch",
            "%t = icmp eq i32 %a, %b\n br i1 %t, label %yes, label %no\n\
             no:\n %y = and i32 %b, %c\n ret i32 %y\nyes:\n %x = xor i32 %a, %c\n ret i32 %x",
            "(branch (eq %0 %1) %bb.3)",
        ),
    ] {
        let input = tools.write(&format!("expression-{name}.ll"), &source(name, body));
        let mut options = apply(model, &[rule], 1);
        options.push(format!(
            "-{}-test-PostLegalizer-steps-error",
            model.names.triple
        ));
        let options = options.iter().map(String::as_str);
        let options: Vec<_> = ["-O2", "-o", "-"].into_iter().chain(options).collect();
        let Err(error) = tools.try_llc(&options, &input) else {
            panic!("{name} ends")
        };
        assert_eq!(last_expression(&error), Some(expected), "{name}: {error}");
        check_harness(&error, true);
    }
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

/// The option that names the `combine` rules to apply.
pub fn named<S: Borrow<str>>(model: &TargetModel, rules: &[S]) -> String {
    format!("-{}-test-combines={}", model.names.triple, rules.join(","))
}

/// The options with which the compiler applies these `combine` rules.
fn apply(model: &TargetModel, rules: &[&str], steps: u32) -> Vec<String> {
    let triple = &model.names.triple;
    // Rules with a name apply also if they save nothing, so some never end without a limit.
    let mut options = vec![format!("-{triple}-test-PostLegalizer-steps={steps}")];
    if !rules.is_empty() {
        options.push(named(model, rules));
    }
    options
}

/// The same, but only where that makes the program cheaper.
fn apply_cheaper(model: &TargetModel, rules: &[&str]) -> Vec<String> {
    let mut options = apply(model, rules, MANY_STEPS);
    let triple = &model.names.triple;
    options.push(format!("-{triple}-test-compare-combines"));
    options.push(format!("-{triple}-test-PostLegalizer-steps-error"));
    options
}

/// The program after the pass that applies `combine` rules.
pub fn after_pass(model: &TargetModel, tools: &Tools, input: &Path, options: &[String]) -> String {
    let run = run_pass(model, tools, input, options);
    run.succeeded();
    run.output
}

/// The same with the messages of the compiler, which the caller has to look at.
fn run_pass(model: &TargetModel, tools: &Tools, input: &Path, options: &[String]) -> Run {
    let stop = format!("-stop-after={}-PostLegalizer-combiner", model.names.triple);
    let options = options.iter().map(String::as_str);
    let options: Vec<_> = ["-O2", &stop, "-o", "-"]
        .into_iter()
        .chain(options)
        .collect();
    tools.llc(&options, input)
}

/// A function of LLVM IR with three numbers, and what it returns.
struct Function {
    body: &'static str,
    /// The `combine` rules to apply.
    rules: &'static [&'static str],
    result: fn(u32, u32, u32) -> u32,
}

/// The text of a function with three numbers.
pub fn source(name: &str, body: &str) -> String {
    format!("define i32 @{name}(i32 %a, i32 %b, i32 %c) {{\n {body}\n}}\n")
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
    // The target of a call has a register class before selection. The rule makes the address
    // of the function of `(address + b) - b`.
    (
        "call_target",
        Function {
            body: "%f = ptrtoint ptr @called to i32\n %x = add i32 %f, %b\n \
                   %o = or i32 %x, %b\n %t = add i32 %o, 20\n %q = inttoptr i32 %t to ptr\n \
                   %r = call i32 %q(i32 %a)\n ret i32 %r\n}\n\n\
                   define i32 @called(i32 %a) {\n %r = xor i32 %a, 5\n ret i32 %r",
            rules: &["cheaper_alone"],
            result: |a, _, _| a ^ 5,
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
    // The same in the address of a load. Otherwise this would return %a.
    (
        "stack_load",
        Function {
            body: "%m = alloca [2 x i32]\n %q = getelementptr i8, ptr %m, i32 4\n \
               store volatile i32 %a, ptr %m\n store volatile i32 %b, ptr %q\n \
               %r = load volatile i32, ptr %q\n ret i32 %r",
            rules: &["wrong_load"],
            result: |_, b, _| b,
        },
    ),
    // The arguments make the condition true and false.
    (
        "new_select",
        Function {
            body: "%x = xor i32 %a, %b\n %r = sub i32 %x, %c\n ret i32 %r",
            rules: &["wrong_select"],
            result: |a, b, c| if b < c { a } else { b },
        },
    ),
    (
        "new_sext8",
        Function {
            body: "%x = xor i32 %a, %b\n %r = sub i32 %x, %c\n ret i32 %r",
            rules: &["wrong_sext8"],
            result: |a, _, _| a as i8 as u32,
        },
    ),
    // Nothing overflows here, but the new subtraction does. If it had `nuw` too, LLVM would
    // conclude that its result has only 4 bits, and leave out the `and` of the rule.
    (
        "flags",
        Function {
            body: "%s = and i32 %a, 15\n %t = or i32 %b, 64\n %d = and i32 %c, 63\n \
               %x = add nuw i32 %s, %t\n %r = sub nuw i32 %x, %d\n ret i32 %r",
            rules: &["wrong_mask"],
            result: |a, _, c| (a & 15).wrapping_sub(c & 63) & 255,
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
    (
        "branch",
        Function {
            body: "%t = icmp eq i32 %a, %b\n br i1 %t, label %yes, label %no\n\
               no:\n ret i32 1\nyes:\n ret i32 %c",
            rules: &["wrong_branch"],
            result: |a, b, c| if a < b { c } else { 1 },
        },
    ),
    // Neither block follows, so there is a jump behind the branch.
    (
        "branch_and_jump",
        Function {
            body: "%t = icmp eq i32 %a, %b\n br i1 %t, label %yes, label %no\n\
               end:\n %r = phi i32 [%x, %yes], [%y, %no]\n ret i32 %r\n\
               yes:\n %x = add i32 %c, %a\n br label %end\n\
               no:\n %y = xor i32 %c, %b\n br label %end",
            rules: &["wrong_branch"],
            result: |a, b, c| if a < b { c.wrapping_add(a) } else { c ^ b },
        },
    ),
    (
        "difference_for_branch",
        Function {
            body: "%x = xor i32 %a, %b\n %t = icmp ne i32 %x, 0\n br i1 %t, label %yes, label %no\n\
               no:\n ret i32 1\nyes:\n ret i32 %c",
            rules: &["difference_for_branch"],
            result: |a, b, c| if a != b { c } else { 1 },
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
    // The new addition is the same as the replaced one, and must not be calculated from it.
    (
        "own_result",
        Function {
            body: "%r = add i32 %a, 5\n ret i32 %r",
            rules: &["join_offsets"],
            result: |a, _, _| a.wrapping_add(5),
        },
    ),
];

/// The one of [`FUNCTIONS`] with this name.
fn function(name: &str) -> &'static Function {
    let (_, function) = FUNCTIONS.iter().find(|(other, _)| *other == name).unwrap();
    function
}

/// Memory for [`ACCESSES`], and two pointers into it. No other file uses it, but LLVM reads
/// each function alone, so it does not know the values.
const MEMORY: &str = "@words = global [8 x i32] zeroinitializer
@fifth = alias i32, getelementptr (i8, ptr @words, i32 16)
@pointers = global [4 x ptr] [ptr @words, ptr @fifth, ptr @words, ptr @fifth]
";

/// Like [`FUNCTIONS`]. `%p` is an address in [`MEMORY`] that LLVM does not know.
const ACCESSES: &[(&str, Function)] = &[
    // A pattern matches the store after the load, but the load stays before it.
    (
        "load_store",
        Function {
            body: "store i32 %a, ptr %p\n %x = load i8, ptr %p\n %y = sext i8 %x to i32\n \
               store i32 %b, ptr %p\n ret i32 %y",
            rules: &["wrong_load8s"],
            result: |a, _, _| a & 0xff,
        },
    ),
    (
        "load8u",
        Function {
            body: "store i32 %a, ptr %p\n %x = load i8, ptr %p\n %y = zext i8 %x to i32\n ret i32 %y",
            rules: &["wrong_load8u"],
            result: |a, _, _| a as i8 as u32,
        },
    ),
    (
        "load16u",
        Function {
            body: "store i32 %a, ptr %p\n %x = load i16, ptr %p\n %y = zext i16 %x to i32\n ret i32 %y",
            rules: &["wrong_load16u"],
            result: |a, _, _| a as i16 as u32,
        },
    ),
    (
        "load16s",
        Function {
            body: "store i32 %a, ptr %p\n %x = load i16, ptr %p\n %y = sext i16 %x to i32\n ret i32 %y",
            rules: &["wrong_load16s"],
            result: |a, _, _| a & 0xffff,
        },
    ),
    (
        "sign_after_load",
        Function {
            body: "store i32 %a, ptr %p\n %x = load i16, ptr %p\n %y = sext i16 %x to i32\n ret i32 %y",
            rules: &["sign_after_load"],
            result: |a, _, _| a as i16 as u32,
        },
    ),
    (
        "load32",
        Function {
            body: "%q = getelementptr i8, ptr %p, i32 4\n store i32 %a, ptr %p\n store i32 %b, ptr %q\n \
               %r = load i32, ptr %q\n ret i32 %r",
            rules: &["wrong_load"],
            result: |a, _, _| a,
        },
    ),
    (
        "loaded_pointer",
        Function {
            body: "store i32 %a, ptr @words\n %w = getelementptr i8, ptr @words, i32 16\n \
               store i32 %b, ptr %w\n %i = ptrtoint ptr %p to i32\n \
               %j = ptrtoint ptr @words to i32\n %o = sub i32 %i, %j\n \
               %t = getelementptr i8, ptr @pointers, i32 %o\n \
               %u = getelementptr i8, ptr %t, i32 4\n %q = load ptr, ptr %u\n \
               %r = load i32, ptr %q\n ret i32 %r",
            rules: &["wrong_load"],
            result: |a, _, _| a,
        },
    ),
    (
        "aligned_load",
        Function {
            body: "store i32 %a, ptr %p\n %r = load i32, ptr %p\n ret i32 %r",
            rules: &["aligned_load"],
            result: |a, _, _| a,
        },
    ),
    // The legalizer makes other loads of this one, which the rule must not change. With
    // the address of the rule, the result would be %a.
    (
        "unaligned_load",
        Function {
            body: "%q = getelementptr i8, ptr %p, i32 4\n store i32 %a, ptr %p\n store i32 %a, ptr %q\n \
               %u = getelementptr i8, ptr %p, i32 2\n %r = load i32, ptr %u, align 1\n ret i32 %r",
            rules: &["aligned_load"],
            result: |a, _, _| a.rotate_left(16),
        },
    ),
    (
        "loaded_call_target",
        Function {
            body: "store ptr @called, ptr %p\n %f = load volatile ptr, ptr %p\n \
                   %r = call i32 %f(i32 %a)\n ret i32 %r\n}\n\n\
                   define i32 @called(i32 %a) {\n %r = xor i32 %a, 5\n ret i32 %r",
            rules: &["aligned_load"],
            result: |a, _, _| a ^ 5,
        },
    ),
    (
        "store8",
        Function {
            body: "store i32 0, ptr %p\n %x = add i32 %a, 8\n %y = trunc i32 %x to i8\n \
               store i8 %y, ptr %p\n %z = load i8, ptr %p\n %r = zext i8 %z to i32\n ret i32 %r",
            rules: &["wrong_store8"],
            result: |a, _, _| a & 0xff,
        },
    ),
    (
        "store16",
        Function {
            body: "store i32 0, ptr %p\n %x = add i32 %a, 8\n %y = trunc i32 %x to i16\n \
               store i16 %y, ptr %p\n %z = load i16, ptr %p\n %r = zext i16 %z to i32\n ret i32 %r",
            rules: &["wrong_store16"],
            result: |a, _, _| a & 0xffff,
        },
    ),
    (
        "store32",
        Function {
            body: "%x = add i32 %a, 8\n store i32 %x, ptr %p\n %r = load i32, ptr %p\n ret i32 %r",
            rules: &["wrong_store32"],
            result: |a, _, _| a,
        },
    ),
    // LLVM knows that this value is a pointer.
    (
        "stored_pointer",
        Function {
            body: "%q = getelementptr i8, ptr %p, i32 8\n store ptr %q, ptr %p\n \
               %r = load i32, ptr %p\n %i = ptrtoint ptr %p to i32\n %d = sub i32 %r, %i\n ret i32 %d",
            rules: &["wrong_store32"],
            result: |_, _, _| 0,
        },
    ),
    (
        "stored_byte",
        Function {
            body: "store i32 0, ptr %p\n %x = and i32 %a, 255\n %y = trunc i32 %x to i8\n \
               store i8 %y, ptr %p\n %z = load i8, ptr %p\n %r = zext i8 %z to i32\n ret i32 %r",
            rules: &["stored_byte"],
            result: |a, _, _| a & 0xff,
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
    let accesses = ACCESSES.iter().map(|access| (MEMORY, access));
    let functions = FUNCTIONS.iter().map(|function| ("", function));
    for (memory, (name, function)) in functions.chain(accesses) {
        // The first or the third word.
        let pointer = match memory {
            "" => "",
            _ => "%n = and i32 %c, 1\n %p = getelementptr [2 x i32], ptr @words, i32 %n\n",
        };
        let source = memory.to_owned() + &*source(name, &format!("{pointer}{}", function.body));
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
    check_flags(model, tools);
    check_ends(model, tools);
    check_expression(model, tools);
    check_costs(model, tools);
    check_estimates(model, tools);
    check_choice(model, tools);
    check_usual(model, tools);
    check_saturating(model, tools);
    check_unknown_price(model, tools);
    check_volatile(model, tools);
    check_alignment(model, tools);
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
        let input = tools.write(&format!("freeze-{name}.ll"), &source(name, &body));
        let options = apply(model, &[rule], steps);
        let output = after_pass(model, tools, &input, &options);
        assert_eq!(
            output.matches("G_FREEZE").count(),
            expected,
            "{name}: {output}"
        );
    }
}

/// New operations have no flags, because a proof says nothing about them.
fn check_flags(model: &TargetModel, tools: &Tools) {
    let function = function("flags");
    let input = tools.write("flags.ll", &source("flags", function.body));
    for (rules, expected) in [(&[][..], 2), (function.rules, 0)] {
        let output = after_pass(model, tools, &input, &apply(model, rules, MANY_STEPS));
        assert_eq!(output.matches("nuw G_").count(), expected, "{output}");
    }
}

/// Rules that lead back to each other or to themselves, also together with LLVM's, reach the limit, and the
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
        ("own_result", &["G_ADD by the rule join_offsets"]),
        (
            "against_llvm",
            &["G_ADD by the rule against_llvm", "G_SUB by LLVM's rule "],
        ),
    ] {
        let function = function(name);
        let input = tools.write(&format!("ends-{name}.ll"), &source(name, function.body));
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
        // Of the last rule, and not of one before it.
        let steps = last_steps(&error);
        let operation = steps.last().and_then(|step| step.split(' ').next());
        let operation = operation.unwrap().trim_start_matches("G_").to_lowercase();
        let expression = last_expression(&error).expect(&error);
        assert!(expression.starts_with(&format!("({operation} ")), "{error}");
        // Each of these steps would cost at least as much as it saves.
        let options = apply_cheaper(model, function.rules);
        let plain = after_pass(model, tools, &input, &[]);
        assert_eq!(after_pass(model, tools, &input, &options), plain, "{name}");
        // The names of 8 steps, although there were many more.
        let steps = error.matches(" by the rule ").count();
        assert_eq!(
            steps + error.matches(" by LLVM's rule ").count(),
            8,
            "{error}"
        );
    }
    check_usual_limit(model, tools);
}

/// The pointers that the functions of [`COSTS`] use.
const POINTER: &str = "%p = inttoptr i32 %x to ptr\n ";

/// Each rule fits here. Whether it applies must depend on what the whole program costs, not
/// only on the operations that it replaces.
const COSTS: &[(&str, &str, &str, bool)] = &[
    // Two instructions become one.
    (
        "alone",
        "cheaper_alone",
        "%o = or i32 %a, %b\n %x = add i32 %o, 20\n ret i32 %x",
        true,
    ),
    // The load contains the addition, so that costs nothing before the step.
    (
        "in_load",
        "cheaper_alone",
        "%o = or i32 %a, %b\n %x = add i32 %o, 20\n POINTER%r = load i32, ptr %p\n ret i32 %r",
        false,
    ),
    (
        "in_store",
        "cheaper_alone",
        "%o = or i32 %a, %b\n %x = add i32 %o, 20\n POINTERstore i32 %c, ptr %p\n ret i32 %c",
        false,
    ),
    // The same for every load, also in another block.
    (
        "in_two_loads",
        "cheaper_alone",
        "%o = or i32 %a, %b\n %x = add i32 %o, 20\n POINTER%r = load volatile i32, ptr %p\n \
         %t = icmp eq i32 %r, %c\n br i1 %t, label %yes, label %no\n\
         no:\n ret i32 1\nyes:\n %s = load i32, ptr %p\n ret i32 %s",
        false,
    ),
    // Something else needs the sum in a register too.
    (
        "in_load_and_result",
        "cheaper_alone",
        "%o = or i32 %a, %b\n %x = add i32 %o, 20\n POINTERstore i32 %c, ptr %p\n ret i32 %x",
        true,
    ),
    (
        "in_load_and_call",
        "cheaper_alone",
        "%o = or i32 %a, %b\n %x = add i32 %o, 20\n POINTER%r = call i32 @f(i32 %x)\n \
         store i32 %r, ptr %p\n ret i32 %r\n}\ndeclare i32 @f(i32)\n\
         define void @end() {\n ret void",
        true,
    ),
    (
        "in_load_and_phi",
        "cheaper_alone",
        "%o = or i32 %a, %b\n %x = add i32 %o, 20\n POINTER%t = icmp eq i32 %a, %c\n \
         br i1 %t, label %yes, label %end\nyes:\n %y = load i32, ptr %p\n br label %end\n\
         end:\n %r = phi i32 [%x, %0], [%y, %yes]\n ret i32 %r",
        true,
    ),
    // The same for the target of a call.
    (
        "call_target",
        "cheaper_alone",
        "%o = or i32 %a, %b\n %x = add i32 %o, 20\n POINTER%r = call i32 %p(i32 %a)\n \
         ret i32 %r",
        true,
    ),
    // The inner operation stays, so the step only exchanges one instruction for another.
    (
        "inner_use",
        "cheaper_alone",
        "%o = or i32 %a, %b\n %x = add i32 %o, 20\n %r = xor i32 %x, %o\n ret i32 %r",
        false,
    ),
    // `$a` was calculated once before the step, and is after it.
    (
        "twice_after",
        "twice_after",
        "%s = xor i32 %a, %c\n %o = sub i32 %s, %b\n %x = add i32 %o, 32\n ret i32 %x",
        true,
    ),
    (
        "smaller",
        "smaller",
        "%x = xor i32 %a, 1000\n ret i32 %x",
        true,
    ),
    (
        "as_large",
        "as_large",
        "%x = xor i32 %a, 201\n ret i32 %x",
        false,
    ),
    (
        "larger",
        "larger",
        "%x = xor i32 %a, 203\n ret i32 %x",
        false,
    ),
    // Size decides only between equal numbers of cycles.
    (
        "faster_but_larger",
        "faster_but_larger",
        "%y = xor i32 %a, 5\n %z = or i32 %b, 6\n %x = sub i32 %y, %z\n ret i32 %x",
        true,
    ),
    (
        "branch",
        "difference_for_branch",
        "%x = xor i32 %a, %b\n %t = icmp ne i32 %x, 0\n br i1 %t, label %yes, label %no\n\
         no:\n ret i32 1\nyes:\n ret i32 %c",
        true,
    ),
    // The difference stays for the result.
    (
        "branch_and_result",
        "difference_for_branch",
        "%x = xor i32 %a, %b\n %t = icmp ne i32 %x, 0\n br i1 %t, label %yes, label %no\n\
         no:\n ret i32 1\nyes:\n ret i32 %x",
        false,
    ),
    (
        "load",
        "load_without_flip",
        "%x = xor i32 %a, 4\n POINTER%r = load i32, ptr %p\n ret i32 %r",
        true,
    ),
    (
        "dearer_load",
        "aligned_load",
        "%x = add i32 %a, 4\n POINTER%r = load i32, ptr %p\n ret i32 %r",
        false,
    ),
    (
        "store",
        "wrong_store8",
        "%x = xor i32 %a, %c\n POINTER%y = add i32 %b, 8\n %z = trunc i32 %y to i8\n \
         store i8 %z, ptr %p\n ret i32 %a",
        true,
    ),
    // Whoever used the result uses the value of the pattern then.
    (
        "value",
        "gives_value",
        "%o = or i32 %a, %b\n %x = add i32 %o, 36\n ret i32 %x",
        true,
    ),
    (
        "value_in_load",
        "gives_value",
        "%y = add i32 %a, 8\n %o = or i32 %y, %b\n %x = add i32 %o, 36\n \
         POINTER%r = load i32, ptr %p\n ret i32 %r",
        true,
    ),
    // The rule fits several times, and never saves anything, because `%b` and the sums have
    // other users far above.
    (
        "used_far_above",
        "add_right",
        "%d = add i32 %b, 185\n %x1 = xor i32 %a, %b\n %x2 = add i32 %b, %x1\n \
         %x3 = add i32 %x2, %a\n %x4 = xor i32 %x3, %b\n %x5 = add i32 %x4, %a\n \
         %x6 = xor i32 %x5, %a\n %x7 = add i32 %x6, %d\n %x8 = add i32 %x7, %b\n \
         %x9 = add i32 %x8, %c\n %r = add i32 %x9, %b\n ret i32 %r",
        false,
    ),
    // `%o` is also the operand of the last operation but one, so it stays.
    (
        "stays_for_other",
        "distribute",
        "%t = icmp ugt i32 %c, %b\n %e = select i1 %t, i32 33, i32 %a\n \
         %u = icmp sle i32 %a, %e\n %s = select i1 %u, i32 %b, i32 223\n \
         %o = xor i32 %s, 188\n %x = and i32 %o, %a\n %y = xor i32 %a, %o\n \
         %r = xor i32 %y, %x\n ret i32 %r",
        false,
    ),
    // LLVM calculates 305419777 & 255, which is much cheaper than both constants.
    (
        "folded_constants",
        "distribute",
        "%o = xor i32 %a, 305419777\n %x = and i32 %o, 255\n ret i32 %x",
        true,
    ),
    // Both users can contain the addition that takes the place of the load.
    (
        "load_to_sum",
        "load_to_sum",
        "%x = xor i32 %a, 4\n POINTER%l = load i16, ptr %p\n %i = zext i16 %l to i32\n \
         %q = inttoptr i32 %i to ptr\n %s = load i32, ptr %q\n store i32 %c, ptr %q\n \
         %r = xor i32 %s, %c\n ret i32 %r",
        true,
    ),
    // The shift of the constant is -128, and not a large positive number.
    (
        "folded_signed_shift",
        "shift_apart",
        "%o = xor i32 %a, -2147483648\n %x = ashr i32 %o, 24\n ret i32 %x",
        false,
    ),
    // After the first step, `%s` is equal to `%k`, which is the one that LLVM knows, because
    // the second step builds something. After the third one, nothing needs `%k`. The last
    // step uses `%s` again.
    (
        "used_again_after_steps",
        "gives_value,smaller,wrong_order",
        "%k = xor i32 %a, %c\n %o = or i32 %a, %b\n %y = add i32 %o, 36\n \
         %s = xor i32 %y, %c\n %m = xor i32 %s, 1000\n \
         %p = or i32 %b, %k\n %q = add i32 %p, 36\n %t = xor i32 %a, %b\n \
         %x = sub i32 %t, %c\n %u = shl i32 %m, %q\n %r = or i32 %x, %u\n ret i32 %r",
        true,
    ),
    // LLVM uses `%s` again, so the step only adds one operation for two.
    (
        "used_again",
        "wrong_order",
        "%s = xor i32 %a, %c\n %o = xor i32 %a, %b\n %x = sub i32 %o, %c\n \
         %r = or i32 %x, %s\n ret i32 %r",
        true,
    ),
];

/// A rule applies exactly where it makes the program cheaper, or smaller at the same cost.
fn check_costs(model: &TargetModel, tools: &Tools) {
    let mut failures = vec![];
    for (name, rule, body, applies) in COSTS {
        let body = body.replace("POINTER", POINTER);
        let input = tools.write(&format!("costs-{name}.ll"), &source(name, &body));
        let run = |options: &[String]| after_pass(model, tools, &input, options);
        let without = run(&[]);
        let with = run(&apply(model, &[rule], MANY_STEPS));
        if without == with {
            failures.push(format!("{name}: the rule does not fit\n{without}"));
        }
        let mut options = apply_cheaper(model, &[rule]);
        let found = run(&options);
        if found != *(if *applies { &with } else { &without }) {
            failures.push(format!("{name}: must apply: {applies}\n{found}"));
        }
        let check = format!("-{}-test-check-combines", model.names.triple);
        let checked = run_pass(model, tools, &input, &[&options[..], &[check]].concat());
        let steps = checked_steps(&checked.errors);
        let is_right = steps.iter().all(|(_, step)| step.planned == step.real);
        if !checked.success || steps.is_empty() == *applies || !is_right {
            failures.push(format!("{name}: {}", checked.errors));
        }
        // Without a known cost there is no step.
        options.push(format!("-{}-test-cost-steps=1", model.names.triple));
        if run(&options) != without {
            failures.push(format!("{name}: applies without a cost"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The way of a new search after a limit is only an estimate. So there is no step, also if
/// the new search has ended.
fn check_estimates(model: &TargetModel, tools: &Tools) {
    let body = "%b8 = trunc i32 %b to i8\n %b32 = sext i8 %b8 to i32\n %s = add i32 %b32, %c\n \
                %s16 = trunc i32 %s to i16\n %s32 = sext i16 %s16 to i32\n \
                %o = or i32 %s32, %a\n %o8 = trunc i32 %o to i8\n %yes = sext i8 %o8 to i32\n \
                %x = xor i32 %b, 1000\n %no = shl i32 %x, %c\n %t = xor i32 %a, 342\n \
                %is = icmp slt i32 %t, 0\n %r = select i1 %is, i32 %yes, i32 %no\n ret i32 %r";
    let input = tools.write("estimates.ll", &source("estimates", body));
    let triple = &model.names.triple;
    // The first search follows 3 rewrites inside each other, and the last new one 2.
    let [with_2, mut options] =
        [2, 3].map(|most| vec![format!("-{triple}-test-cost-rewrites={most}")]);
    let without = after_pass(model, tools, &input, &options);
    options.extend(apply_cheaper(model, &["smaller"]));
    assert_ne!(after_pass(model, tools, &input, &options), without);
    options.push(format!("-{triple}-test-costs"));

    // The steps of the search with 2 rewrites are enough for the last search, but not for the
    // first. A fixed number would be too high as soon as the first search needs fewer steps.
    let most_steps = |options: &[String]| -> u32 {
        let run = run_pass(model, tools, &input, options);
        assert!(run.success, "{}", run.errors);
        let searches = run.errors.lines().filter_map(|line| {
            let (steps, _) = line
                .strip_prefix("costs estimates in ")?
                .split_once(" steps")?;
            Some(steps.parse::<u32>().unwrap())
        });
        searches.max().unwrap()
    };
    let limit = most_steps(&[&with_2[..], &options[1..]].concat());
    assert!(most_steps(&options) > limit);
    options.push(format!("-{triple}-test-cost-steps={limit}"));
    let run = run_pass(model, tools, &input, &options);
    assert!(run.success, "{}", run.errors);
    let found = " steps and with 2 rewrites: ";
    assert!(run.errors.contains(found), "{}", run.errors);
    assert_eq!(run.output, without);
}

/// Of several results, the cheapest one wins, then the first in the file.
fn check_choice(model: &TargetModel, tools: &Tools) {
    let body = "%o = or i32 %a, %b\n %s = add i32 %o, 24\n %x = xor i32 %s, 3\n ret i32 %x";
    let input = tools.write("choice.ll", &source("choice", body));
    let run = |options: &[String]| after_pass(model, tools, &input, options);
    let all = ["saves_1", "saves_2", "saves_2_too"];
    let [_, best, equal] = all.map(|rule| run(&apply(model, &[rule], MANY_STEPS)));
    assert_ne!(best, equal);
    for names in [&all[..], &all[..2], &["saves_2_too", "saves_2", "saves_1"]] {
        assert_eq!(run(&apply_cheaper(model, names)), best, "{names:?}");
    }

    // The same for the ways in which one rule fits: only one of them leaves out the value
    // that is calculated.
    for (name, or) in [("first", "%s, %b"), ("second", "%b, %s")] {
        let body =
            format!("%s = and i32 %a, %c\n %o = or i32 {or}\n %x = add i32 %o, 28\n ret i32 %x");
        let input = tools.write(&format!("choice-{name}.ll"), &source(name, &body));
        let output = after_pass(model, tools, &input, &apply_cheaper(model, &["only_one"]));
        let count = |operation| output.matches(operation).count();
        assert_eq!(
            [count("= G_XOR"), count("= G_AND")],
            [1, 0],
            "{name}: {output}"
        );
    }
}

/// An ordinary rule applies without an option. If the option names other rules, only they do.
fn check_usual(model: &TargetModel, tools: &Tools) {
    let body = "%o = or i32 %a, 77\n %n = and i32 %a, 77\n %x = sub i32 %o, %n\n ret i32 %x";
    let input = tools.write("usual.ll", &source("usual", body));
    let run = |options: &[String]| after_pass(model, tools, &input, options);
    let found = run(&[]);
    let count = |output: &str| ["= G_XOR", "= G_SUB"].map(|name| output.matches(name).count());
    assert_eq!(count(&found), [1, 0], "{found}");
    assert_eq!(run(&apply_cheaper(model, &[test_rules::USUAL])), found);
    let found = run(&apply_cheaper(model, &["smaller"]));
    assert_eq!(count(&found), [0, 1], "{found}");
}

/// What the compiler prints about a step with `-test-check-combines`.
#[derive(Debug)]
struct CheckedStep {
    /// Of cycles and bytes.
    planned: [i64; 2],
    real: [i64; 2],
    /// The step changes an expression that sees it only through the condition of a `select`.
    is_in_condition: bool,
}

fn checked_steps(errors: &str) -> Vec<(String, CheckedStep)> {
    let lines = errors.lines().filter(|line| line.starts_with("checked "));
    let steps = lines.map(|line| {
        let (start, real) = line.split_once(" real ").expect(line);
        let planned: Vec<_> = start.split(' ').skip(3).collect();
        let real: Vec<_> = real.split(' ').collect();
        let numbers = |words: &[&str]| [0, 1].map(|index| words[index].parse().expect(line));
        let step = CheckedStep {
            planned: numbers(&planned),
            real: numbers(&real),
            is_in_condition: real.get(2) == Some(&"condition"),
        };
        (line.to_owned(), step)
    });
    steps.collect()
}

/// A long chain of operations. Each instruction for a load, store or address covers some of
/// them, so the trees of the selection cut it at many places.
pub fn chain(rng: &mut StdRng, name: &str, length: usize) -> String {
    let mut body = String::new();
    let mut last = "%a".to_owned();
    for index in 0..length {
        let operation = ["add", "add", "add", "xor", "and", "or", "sub", "shl"]
            .choose(rng)
            .unwrap();
        let other = match rng.random_range(0..5) {
            _ if *operation == "shl" => rng.random_range(1..4).to_string(),
            0 => "%b".into(),
            1 => "%c".into(),
            2 if index > 0 => format!("%v{}", rng.random_range(0..index)),
            _ => [1, 4, 8, 127, 128, 255, 1000, -1, -200]
                .choose(rng)
                .unwrap()
                .to_string(),
        };
        writeln!(body, " %v{index} = {operation} i32 {last}, {other}").unwrap();
        last = format!("%v{index}");
        if rng.random_ratio(1, 6) {
            writeln!(body, " %p{index} = inttoptr i32 {last} to ptr").unwrap();
            writeln!(body, " %l{index} = load i32, ptr %p{index}").unwrap();
            writeln!(body, " %s{index} = xor i32 %l{index}, {last}").unwrap();
            last = format!("%s{index}");
        }
    }
    source(name, &format!("{body} ret i32 {last}"))
}

/// Functions in which a step seems to save something, or more than it does, if constants or
/// casts count for the depth to which the compiler reads an expression.
const BELOW: &str = "
define i32 @constant(i32 %a, i32 %b, i32 %c) {
 %x = add i32 %b, 300
 store volatile i32 %x, ptr null
 %v0 = add i32 %c, 1
 %v1 = sub i32 %v0, %x
 %v2 = add i32 %v1, %b
 %v3 = add i32 %v2, %x
 %v4 = add i32 %v3, %c
 ret i32 %v4
}
define i32 @constant_in_address(i32 %a, i32 %b, i32 %c) {
 %v2 = add i32 %b, 6
 %x = add i32 %b, 100
 store volatile i32 %x, ptr null
 %p = inttoptr i32 %v2 to ptr
 %q = getelementptr i8, ptr %p, i32 %b
 %w = getelementptr i8, ptr %q, i32 %a
 %l = load i32, ptr %w
 ret i32 %l
}
define i32 @cast(i32 %a, i32 %b, i32 %c) {
 %x = add i32 %b, 300
 store volatile i32 %x, ptr null
 %v0 = xor i32 %x, %a
 %v1 = xor i32 %v0, %a
 %v2 = add i32 %v1, %c
 %v3 = and i32 %v2, 6
 %v4 = or i32 %v3, 127
 %p = inttoptr i32 %v4 to ptr
 %q = getelementptr i8, ptr %p, i32 %x
 %w = getelementptr i8, ptr %q, i32 %b
 %l = load i32, ptr %w
 ret i32 %l
}
";

/// How many cycles the selected instructions of each function take. Leaves out how a branch
/// chooses between two values, so the functions may have no `select`.
fn selected_cycles(isa: &str, model: &TargetModel, text: &str) -> HashMap<String, i64> {
    let numbers = RuleNumbers::get(isa, model);
    let (set, _) = test_rules::all_rules(model);
    let mut all = HashMap::new();
    let mut name = "";
    for line in text.lines() {
        if let Some(next) = line.strip_prefix("name:") {
            name = next.trim();
        }
        assert!(!line.contains(" P_SELECT "), "{line}");
        let cycles = match numbers.rule_in(line) {
            Some((name, _)) => {
                let rule = set.rules.iter().find(|rule| rule.name == name).unwrap();
                rule.cost(model).unwrap()
            }
            // Each instruction of toyshort takes one cycle.
            None => u32::from(line.contains(" I_")),
        };
        *all.entry(name.to_owned()).or_default() += i64::from(cycles);
    }
    all
}

/// The expected change must also be that of the selected instructions. The compiler
/// calculates the cost of a function as it does for a step, so it cannot see its own
/// mistakes.
///
/// Returns how many functions had a step.
fn check_selected(
    isa: &str,
    model: &TargetModel,
    tools: &Tools,
    input: &Path,
    rules: &[&str],
) -> usize {
    let triple = &model.names.triple;
    let run = |rules: &[&str]| {
        let options = [
            "-O2".to_owned(),
            "-stop-after=instruction-select".into(),
            "-o".into(),
            "-".into(),
            // LLVM's own rules would do other things after a step.
            format!("-{triple}postlegalizercombiner-disable-rule=*"),
            format!("-{triple}-test-check-combines"),
        ];
        let options = [&options[..], &apply_cheaper(model, rules)].concat();
        let options: Vec<_> = options.iter().map(String::as_str).collect();
        let run = tools.llc(&options, input);
        assert!(run.success, "{}", run.errors);
        run
    };
    let [without, with] = [run(&[]), run(rules)];
    let [before, after] = [&without, &with].map(|run| selected_cycles(isa, model, &run.output));
    let mut planned: BTreeMap<String, i64> = BTreeMap::new();
    for (line, step) in checked_steps(&with.errors) {
        let function = line["checked ".len()..].split_once(':').unwrap().0;
        *planned.entry(function.into()).or_default() += step.planned[0];
    }
    let wrong = planned.iter().filter_map(|(name, planned)| {
        let real = after[name] - before[name];
        (real != *planned).then(|| format!("{name}: planned {planned}, selected {real}"))
    });
    let wrong: Vec<_> = wrong.collect();
    assert!(wrong.is_empty(), "{rules:?}\n{}", wrong.join("\n"));
    planned.len()
}

/// The change that the comparison expects of a step must be the real one of the whole
/// function, which the compiler calculates from nothing.
pub fn check_real_costs(isa: &str, model: &TargetModel, tools: &Tools) {
    if !rules::has_test_rules(isa) {
        println!("only {} has `combine` rules", test_rules::ISA);
        return;
    }
    let names = test_rules::right_combines();
    let triple = &model.names.triple;
    let options = [
        "-O2".to_owned(),
        "-verify-machineinstrs".into(),
        format!("-{triple}-test-compare-combines"),
    ];
    let check = format!("-{triple}-test-check-combines");
    let library = run::library(tools);
    let mut rng = StdRng::seed_from_u64(41);
    let chains = |rng: &mut StdRng| {
        let chains = (0..200).map(|index| chain(rng, &format!("f{index}"), 5 + index % 40));
        chains.collect::<String>()
    };
    let chains = tools.write("real-costs-chains.ll", &chains(&mut rng));
    let below = tools.write("real-costs-below.ll", BELOW);
    let mut selected = check_selected(isa, model, tools, &below, &["add_right"]);
    let mut wrong = vec![];
    let [mut compared, mut unseen] = [0; 2];
    // All rules together change the function more often, and each one alone cannot hide
    // behind another.
    for rules in std::iter::once(&names[..]).chain(names.chunks(1)) {
        let named = named(model, rules);
        let options: Vec<_> = options.iter().chain([&named]).map(|o| &**o).collect();
        let count = if rules.len() > 1 { 100 } else { 20 };
        selected += check_selected(isa, model, tools, &chains, rules);
        let random =
            select::check_functions(model, tools, &library, (Body::Mixed(30), count), &options);
        for file in [&random, &chains] {
            let run = tools.llc(&[&options[..], &[&check, "-o", "-"]].concat(), file);
            assert!(run.success, "{}", run.errors);
            for (line, step) in checked_steps(&run.errors) {
                compared += 1;
                unseen += usize::from(step.is_in_condition);
                let is_right = step.planned == step.real && step.real < [0, 0];
                if !is_right && !step.is_in_condition {
                    wrong.push(line);
                }
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {compared} steps differ:\n{}",
        wrong.len(),
        wrong[..wrong.len().min(20)].join("\n")
    );
    println!("{compared} steps change the function as expected, {unseen} could differ");
    println!("{selected} functions with steps also have the selected instructions as expected");
    assert!(selected > 50);
    assert!(compared > 500 && unseen * 10 < compared);
}

/// Without a number from the test, a function has 7 steps for each operation that it has when
/// the pass starts. Users hear nothing about it.
fn check_usual_limit(model: &TargetModel, tools: &Tools) {
    let triple = &model.names.triple;
    let rules = named(model, &["circle_forth", "circle_back"]);
    let error = format!("-{triple}-test-PostLegalizer-steps-error");
    let stop = format!("-stop-before={triple}-PostLegalizer-combiner");
    for count in [1, 6] {
        let xors = (1..=count).map(|n| format!(" %x{n} = xor i32 %x{}, %b\n", n - 1));
        let source = format!(
            "define i32 @f(i32 %x0, i32 %b) {{\n{} ret i32 %x{count}\n}}\n",
            xors.collect::<String>()
        );
        let input = tools.write(&format!("usual-limit-{count}.ll"), &source);
        let options = ["-O2", "-o", "-", &rules];
        tools.llc(&options, &input).succeeded();

        let before = tools.llc(&[&options[..], &[&stop]].concat(), &input);
        before.succeeded();
        assert_eq!(before.output.matches("= G_XOR").count(), count);
        // Copies of the two arguments and the result, and the return.
        let limit = format!("reached its limit of {} steps", 7 * (count + 4));
        let run = tools.try_llc(&[&options[..], &[&error]].concat(), &input);
        let error = run.map_or_else(|error| error, |run| run.errors);
        assert!(error.contains(&limit), "no {limit:?} in {error}");
    }
}

/// Operations as they are right after the legalizer, for those that it does not leave.
fn legalized(name: &str, body: &str) -> String {
    format!(
        "---\nname: {name}\nlegalized: true\ntracksRegLiveness: true\nbody: |\n  bb.0:\n    \
         %x:_(s32) = IMPLICIT_DEF\n    %p:_(p0) = IMPLICIT_DEF\n    {body}\n...\n"
    )
}

/// Two operations contain the operands of the pattern, so nothing needs these in a register.
/// The new operation does. If no rule can write them alone, the cost is not known then.
fn check_unknown_price(model: &TargetModel, tools: &Tools) {
    let pass = format!("-run-pass={}-PostLegalizer-combiner", model.names.triple);
    for (operation, applies) in [("G_ABDS", false), ("G_XOR", true)] {
        let body = format!(
            "%y:_(s32) = IMPLICIT_DEF\n    %z:_(s32) = IMPLICIT_DEF\n    \
             %c:_(s32) = G_CONSTANT i32 20\n    %v:_(s32) = {operation} %x, %y\n    \
             %w:_(s32) = {operation} %y, %z\n    %o:_(s32) = G_OR %v, %w\n    %r:_(s32) = G_ADD %o, %c\n    \
             G_STORE %r(s32), %p(p0) :: (store (s32))\n    \
             %s:_(s32) = G_OR %w, %v\n    G_STORE %s(s32), %p(p0) :: (store (s32))"
        );
        let input = tools.write(
            &format!("unknown-{operation}.mir"),
            &legalized("unknown", &body),
        );
        let rules = ["cheaper_alone"];
        for (options, applies) in [
            (apply(model, &rules, MANY_STEPS), true),
            (apply_cheaper(model, &rules), applies),
        ] {
            let options = options.iter().map(String::as_str);
            let options: Vec<_> = [&*pass, "-o", "-"].into_iter().chain(options).collect();
            let run = tools.llc(&options, &input);
            run.succeeded();
            assert_eq!(run.output.contains("G_SUB"), applies, "{}", run.output);
        }
    }
}

/// No rule of LLVM's applies to a shift that saturates, also after the legalizer, but ours
/// do. The legalizer of most ISAs leaves no such shift, so this begins right after it.
fn check_saturating(model: &TargetModel, tools: &Tools) {
    // Without the exception, one of LLVM's rules makes one shift of both.
    let source = |second: u32| {
        let body = format!(
            "%one:_(s32) = G_CONSTANT i32 1\n    %two:_(s32) = G_CONSTANT i32 {second}\n    \
             %a:_(s32) = G_USHLSAT %x, %one\n    %c:_(s32) = G_USHLSAT %a, %two\n    \
             G_STORE %c(s32), %p(p0) :: (store (s32))"
        );
        legalized("shifts", &body)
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

/// The accesses to `volatile` memory stay the same ones, in the same order, also if the
/// result is used twice or never.
fn check_volatile(model: &TargetModel, tools: &Tools) {
    let source = "define i32 @volatile(ptr %p, i32 %b) {
 %q = getelementptr i8, ptr %p, i32 4
 %x = load volatile i32, ptr %q
 %y = xor i32 %x, %b
 %z = or i32 %y, %x
 %n = load volatile i32, ptr %q
 %s = add i32 %z, 8
 store volatile i32 %s, ptr %p
 %l = load volatile i8, ptr %p
 %e = zext i8 %l to i32
 store volatile i32 %e, ptr %q
 store volatile i32 %e, ptr %q
 ret i32 %e
}
";
    let input = tools.write("volatile.ll", source);
    let run = |rules: &[&str]| {
        let options = apply(model, rules, MANY_STEPS);
        let output = after_pass(model, tools, &input, &options);
        let accesses = output.lines().filter_map(|line| line.split_once(" :: "));
        let (operations, memory): (Vec<_>, Vec<_>) = accesses
            .map(|(operation, memory)| (operation.to_owned(), memory.to_owned()))
            .unzip();
        (operations, memory)
    };
    let (operations, memory) = run(&[]);
    assert_eq!(memory.len(), 6, "{memory:?}");
    let (changed, same) = run(&["wrong_load", "wrong_load8u", "wrong_store32"]);
    assert_eq!(memory, same);
    let count =
        |operations: &[String], name| operations.iter().filter(|line| line.contains(name)).count();
    assert_eq!(count(&operations, "G_ZEXTLOAD"), 1, "{operations:?}");
    assert_eq!(count(&changed, "G_SEXTLOAD"), 1, "{changed:?}");
    assert_eq!(count(&changed, "G_LOAD"), 2, "{changed:?}");
    assert_eq!(count(&changed, "G_STORE"), 3, "{changed:?}");
}

/// No rule changes an access with less alignment than the ISA requires. The legalizer leaves
/// none, so this begins right after it.
fn check_alignment(model: &TargetModel, tools: &Tools) {
    assert!(model.machine.strict_alignment);
    let pass = format!("-run-pass={}-PostLegalizer-combiner", model.names.triple);
    let rules = apply(model, &["wrong_load"], MANY_STEPS);
    for (alignment, is_changed) in [(1, false), (2, false), (4, true)] {
        let source = format!(
            "---\nname: alignment\nlegalized: true\ntracksRegLiveness: true\nbody: |\n  bb.0:\n    \
             %p:_(p0) = IMPLICIT_DEF\n    %four:_(s32) = G_CONSTANT i32 4\n    \
             %q:_(p0) = G_PTR_ADD %p, %four\n    \
             %x:_(s32) = G_LOAD %q(p0) :: (load (s32), align {alignment})\n    \
             G_STORE %x(s32), %p(p0) :: (store (s32))\n...\n"
        );
        let input = tools.write(&format!("alignment-{alignment}.mir"), &source);
        let options = [&*pass, "-o", "-"].into_iter();
        let options: Vec<_> = options.chain(rules.iter().map(String::as_str)).collect();
        let run = tools.llc(&options, &input);
        run.succeeded();
        let is_same = run.output.contains("G_LOAD %q(p0)");
        assert_eq!(is_same, !is_changed, "{alignment}: {}", run.output);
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

/// The other tests rely on which of the rules are right.
pub fn check_answers(isa: &str, model: &TargetModel) {
    if !rules::has_test_rules(isa) {
        println!("only {} has `combine` rules", test_rules::ISA);
        return;
    }
    let right = test_rules::right_combines();
    for rule in test_rules::combines(model) {
        let answer = prover::prove(model, &rule, Duration::from_secs(60)).unwrap();
        let is_expected = match right.contains(&&*rule.name) {
            true => matches!(answer, prover::Answer::Proved),
            false => matches!(answer, prover::Answer::Wrong(_)),
        };
        assert!(is_expected, "{}: {answer:?}", rule.name);
    }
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
