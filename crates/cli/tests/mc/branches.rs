//! Tests branches and loads of nearby words whose distance is close to the
//! limit. The assembler reports those that cannot reach their target.
use std::fmt::Write;

use model::{Destination, TargetModel};
use rand::{RngExt, SeedableRng, rngs::StdRng};

use crate::{run, tools::Tools};

/// No test needs more code than this between two places.
const MAX_REACH: i64 = 1 << 21;

/// A power of two that a jump or branch reaches backwards, but not twice that.
/// Nothing for those without a distance or with a very long one.
pub fn reach(model: &TargetModel, form: usize) -> Option<i64> {
    let transfer = model.instructions[form].transfer.as_ref()?;
    let Destination::Label(operand) = transfer.target else {
        return None;
    };
    let operand = &model.syntax.forms[form].operands[operand];
    let distances = (2..).map(|bits| 1 << bits);
    let reached = distances
        .take_while(|distance| *distance <= 2 * MAX_REACH && operand.encode(-distance).is_ok());
    reached.last().filter(|distance| *distance <= MAX_REACH)
}

/// Compares `x` with constants, and then writes to memory. Each comparison that
/// is true branches to the end.
fn function(name: &str, constants: &[u32], stores: usize) -> String {
    let mut text = format!("define i32 @{name}(i32 %x) {{\n  br label %link0\n");
    for (index, constant) in constants.iter().enumerate() {
        let next = index + 1;
        let constant = *constant as i32;
        writeln!(
            text,
            "link{index}:\n  %c{index} = icmp eq i32 %x, {constant}\n  \
             br i1 %c{index}, label %far, label %link{next}"
        )
        .unwrap();
    }
    writeln!(text, "link{}:", constants.len()).unwrap();
    text += &"  store volatile i32 %x, ptr @memory\n".repeat(stores);
    text + "  ret i32 2\nfar:\n  ret i32 1\n}\n"
}

pub fn check(model: &TargetModel, tools: &Tools) {
    let mut rng = StdRng::seed_from_u64(0);
    let constants: Vec<u32> = (0..80).map(|_| rng.random()).collect();
    let conditional = model.instructions.iter().enumerate().filter(|(_, facts)| {
        let transfer = facts.transfer.as_ref();
        transfer.is_some_and(|transfer| transfer.conditional)
    });
    let reaches = conditional.filter_map(|(form, _)| reach(model, form));
    // Loads of words do not reach further than this either.
    let mut reaches: Vec<_> = reaches.filter(|reach| *reach <= 1 << 18).collect();
    reaches.push(4096);
    reaches.sort();
    reaches.dedup();
    for level in ["-O0", "-O2"] {
        let compile = |kind: &str, shapes: &[(usize, usize)]| {
            let functions = shapes.iter().enumerate().map(|(index, (links, stores))| {
                function(&format!("f{index}"), &constants[..*links], *stores)
            });
            let functions: String = functions.collect();
            let ir = format!("@memory = global i32 0\n{functions}");
            let arguments = [level, "-verify-machineinstrs"];
            let name = format!("branches-{kind}{level}.ll");
            run::compile(model, tools, &name, &ir, &arguments, &[])
        };
        let mut shapes: Vec<_> = (1..=constants.len()).map(|links| (links, 0)).collect();
        for links in [3, 20] {
            let sizes = compile("sizes", &[(links, 0), (links, 100), (links, 0)]);
            let start = |index: usize| sizes.symbol(&format!("f{index}")).unwrap() as i64;
            let fixed = start(1) - start(0);
            let store = (start(2) - start(1) - fixed) / 100;
            for reach in &reaches {
                let limit = (reach - fixed) / store;
                let stores = (limit - 50).max(1)..limit + 30;
                // These functions are large, so only a few of them.
                let step = if *reach > 8192 { 8 } else { 1 };
                shapes.extend(stores.step_by(step).map(|stores| (links, stores as usize)));
            }
        }
        let program = compile("limits", &shapes);
        let mut caller = program.caller();
        for (index, (links, stores)) in shapes.iter().enumerate() {
            let equal = [constants[0], constants[links - 1]].map(|x| (x, 1));
            for (x, expected) in [equal[0], equal[1], (0, 2)] {
                let found = run::call(&program, &mut caller, &format!("f{index}"), &[x]);
                assert_eq!(found[0], expected, "{links} links, {stores} stores, {x:#x}");
            }
        }
        println!(
            "{} functions near the reaches {reaches:?} {level}",
            shapes.len()
        );
    }
}
