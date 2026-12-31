//! The passes that apply combining rules: how many steps they make in each function,
//! and when that ends.
use std::fs;

use model::TargetModel;
use programs::{programs, stem};

use crate::{
    run::{self, Test, compile_c, expected_output, run_all},
    tools::{Excuse, Tools},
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
