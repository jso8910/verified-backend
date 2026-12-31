//! The passes that apply combining rules: how many steps they make in each function,
//! and when that ends.
use std::fs;

use model::TargetModel;
use programs::{programs, stem};

use crate::{
    run::{Test, compile_c, expected_output, run_all},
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

/// Without a single step before the legalizer, a copy of an undefined vector that nobody
/// uses stays, and selection refuses it. Normally that pass always removes it.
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
    }
}
