//! Tests of the machine-code layer that `vb generate` writes, with LLVM's tools
//! built from it. `scripts/e2e.sh ISA mc` builds them and runs this.
mod assembler;
mod branches;
mod calls;
mod clang;
mod codegen;
mod combines;
mod constants;
mod copies;
#[path = "../../../../tests/expressions.rs"]
mod expressions;
mod forms;
mod frames;
#[path = "../../../../tests/hand_written.rs"]
mod hand_written;
mod marks;
mod mixes;
mod operations;
mod passes;
#[path = "../common/random_number.rs"]
mod random_number;
mod refused;
mod relocations;
#[path = "../common/rule_queries.rs"]
mod rule_queries;
mod rules;
mod run;
mod select;
mod setjmp;
mod suites;
#[path = "../common/test_rules.rs"]
mod test_rules;
mod tools;
mod unread;
mod work_list;

use anyhow::Result;
use cli::with_model;
use model::TargetModel;
use programs::suites::Suite;
use tools::Tools;

/// What a check looks at.
struct Target<'a> {
    isa: &'a str,
    model: &'a TargetModel<'a>,
    machine_number: u16,
    tools: &'a Tools<'a>,
}

fn with_target(check: impl FnOnce(&Target)) -> Result<()> {
    let isa =
        std::env::var("VB_ISA").map_err(|_| anyhow::anyhow!("VB_ISA must name a public ISA"))?;
    with_model(&isa, |model, machine_number| {
        check(&Target {
            isa: &isa,
            model,
            machine_number,
            tools: &Tools::new(model, machine_number),
        });
        Ok(())
    })
}

/// Makes each check a test of its own, so that they run in parallel.
macro_rules! checks {
    ($($name:ident: $check:expr;)*) => {$(
        #[test]
        #[ignore = "needs LLVM's tools, run scripts/e2e.sh ISA mc"]
        fn $name() -> Result<()> {
            with_target($check)
        }
    )*};
}

checks! {
    clang_calls: |t| clang::check(t.model.abi, t.tools);
    lowered_calls: |t| calls::check(t.model, t.tools);
    codegen_scaffolding: |t| codegen::check(t.model, t.machine_number, t.tools);
    loops_without_counter: |t| codegen::check_loop(t.tools);
    merged_variables: |t| passes::check_merged(t.isa, t.model, t.tools);
    promoted_calculations: |t| passes::check_promoted(t.isa, t.model, t.tools);
    constants_of_loops: |t| constants::check_loops(t.isa, t.model, t.tools);
    constants_again: |t| constants::check_again(t.isa, t.model, t.tools);
    constant_arguments: |t| constants::check_arguments(t.isa, t.model, t.tools);
    constant_arguments_selected: |t| constants::check_selected_arguments(t.isa, t.model, t.tools);
    repeated_constants: |t| constants::check_programs(t.isa, t.model, t.tools);
    frame_addresses: |t| constants::check_addresses(t.isa, t.model, t.tools);
    plain_addresses: |t| codegen::check_plain_addresses(t.tools);
    unsupported_features: |t| codegen::check_unsupported(t.model, t.tools);
    refused_features: |t| refused::check(t.model, t.tools);
    many_long_jumps: |t| refused::check_many_long_jumps(t.isa, t.tools);
    many_arguments: |t| refused::check_many_arguments(t.isa, t.tools);
    combining: |t| codegen::check_combining(t.model, t.tools);
    saturating_shifts: |t| combines::check_saturating_shifts(t.model, t.tools);
    combining_steps: |t| combines::check_steps(t.isa, t.model, t.tools);
    answers_about_combines: |t| combines::check_answers(t.isa, t.model);
    applied_combines: |t| combines::check_applied(t.isa, t.model, t.tools);
    numbers_of_combines: |t| combines::check_numbers(t.isa, t.model, t.tools);
    rule_constants: |t| rules::check(t.isa, t.model, t.tools);
    memory_operands: |t| rules::check_memory_operands(t.isa, t.model, t.tools);
    calls_of_setjmp: |t| setjmp::check(t.model, t.tools);
    rule_calculations: |t| rules::check_calculations(t.isa, t.model, t.tools);
    single_function: |t| _ = run::check_return(t.model, t.tools, "single-function.mir");
    c_programs: |t| drop(run::check_programs(t.isa, t.model, t.tools));
    without_frame_pointer: |t| run::check_without_frame_pointer(t.isa, t.model, t.tools);
    unused_functions: |t| run::check_unused(t.tools);
    embench: |t| drop(run::check_embench(t.isa, t.model, t.tools));
    mix_options: |t| mixes::check_options(t.isa, t.model, t.tools);
    mixes_with_mistakes: |t| mixes::check_mistakes(t.isa, t.model, t.tools);
    random_mixes: |t| mixes::check(t.isa, t.model, t.tools);
    installed_clang: |t| run::check_installed_clang(t.isa, t.model, t.tools);
    device_libraries: |t| suites::check_suite(Suite::DeviceLibraries, t.isa, t.model, t.tools);
    tacle_bench: |t| suites::check_suite(Suite::TacleBench, t.isa, t.model, t.tools);
    gcc_torture: |t| suites::check_torture(t.isa, t.model, t.tools);
    rule_marks: |t| marks::check(t.isa, t.model, t.tools);
    marks_of_kinds: |t| marks::check_kinds(t.isa, t.model, t.tools);
    marks_of_own_accesses: |t| marks::check_own_accesses(t.isa, t.model, t.tools);
    uses_of_rules: |t| marks::check_uses(t.isa, t.model, t.tools);
    operations_of_roots: |t| marks::check_operations(t.isa, t.model, t.tools);
    stack_frames: |t| frames::check(t.isa, t.model, t.tools);
    scavenger_slots: |t| frames::check_scavenger_slots(t.isa, t.model, t.tools);
    distances: |t| branches::check(t.isa, t.model, t.tools);
    words_after_jumps: |t| branches::check_words_after_jumps(t.model, t.tools);
    words_backwards: |t| branches::check_words_backwards(t.model, t.tools);
    equal_jumps: |t| branches::check_equal_jumps(t.model, t.tools);
    opposite_branches: |t| branches::check_opposites(t.isa, t.model, t.tools);
    turned_branches: |t| branches::check_turned(t.isa, t.model, t.tools);
    opposite_branch_condition: |t| branches::check_opposite_condition(t.isa, t.model, t.tools);
    work_list: |t| work_list::check(t.isa, t.model, t.tools);
    real_costs_of_steps: |t| combines::check_real_costs(t.isa, t.model, t.tools);
    costs_of_steps: |t| work_list::check_costs_of_steps(t.isa, t.model, t.tools);
    limits_in_larger_expressions: |t| work_list::check_limits(t.isa, t.model, t.tools);
    remembered_answers: |t| work_list::check_remembered(t.isa, t.model, t.tools);
    nested_conditions: |t| work_list::check_nested_conditions(t.isa, t.model, t.tools);
    selection: |t| select::check(t.isa, t.model, t.tools);
    checks_before_operations: |t| select::check_checks(t.isa, t.tools);
    undefined_values: |t| select::check_undefined(t.tools);
    unread_registers: |t| unread::check(t.model, t.tools);
    flags_by_operator: |t| unread::check_operators(t.isa, t.model, t.tools);
    special_operations: |t| operations::check(t.isa, t.model, t.tools);
    fixed_point: |t| operations::check_fixed_point(t.tools);
    wide_copies: |t| copies::check(t.model, t.tools);
    round_trips: |t| forms::check(t.model, t.tools);
    objects: |t| forms::check_object(t.model, t.machine_number, t.tools);
    fixups: |t| relocations::check(t.model, t.machine_number, t.tools);
    other_assembler: |t| assembler::check(t.isa, t.model, t.tools);
}
