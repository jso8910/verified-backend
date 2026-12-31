//! Tests branches and loads of nearby words whose distance is close to the
//! limit. The assembler reports those that cannot reach their target.
use std::fmt::Write;

use model::{Destination, TargetModel};
use rand::{RngExt, SeedableRng, rngs::StdRng};

use crate::{
    rules::{self, RuleNumbers},
    run,
    test_rules::{self, CONDITIONAL, FORWARD, OPPOSITE, base_rules},
    tools::Tools,
};

/// Which rules of [`test_rules`] share a pseudo-instruction, and which do not.
const SHARING: [&str; 2] = ["test_branch_short_eq", "test_branch_long_ne"];
const NOT_SHARING: [&str; 2] = ["test_branch_plain_eq", "test_branch_register_ne"];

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

/// LLVM turns a branch around if its target is too far away, or if this saves a
/// jump. `-O0` leaves the first comparison of two alone.
pub fn check_opposites(isa: &str, model: &TargetModel, tools: &Tools) {
    let numbers = RuleNumbers::get(isa, model);
    let store = "  store volatile i32 %x, ptr @memory\n";
    let function = |name: &str, condition: &str| {
        let stores = store.repeat(200);
        format!(
            "define i32 @{name}(i32 %x, i32 %y) {{\n{condition}\
             \x20 br i1 %c, label %yes, label %no\n\
             no:\n{stores}  ret i32 0\nyes:\n  ret i32 1\n}}\n"
        )
    };
    let nested = |inner: &str, outer: &str| {
        format!(
            "  %i = icmp {inner} i32 %x, %y\n  %w = zext i1 %i to i32\n  \
             %c = icmp {outer} i32 %w, 0\n"
        )
    };
    let moved = |comparison: &str, constant: i32| {
        format!("  %m = add i32 %x, 85\n  %c = icmp {comparison} i32 %m, {constant}\n")
    };
    type Expected = fn(i32, i32) -> bool;
    let cases: [(&str, String, Expected); 10] = [
        ("lts_is_0", nested("slt", "eq"), |x, y| x >= y),
        ("ges_is_not_0", nested("sge", "ne"), |x, y| x >= y),
        ("ges_is_0", nested("sge", "eq"), |x, y| x < y),
        ("lts_is_not_0", nested("slt", "ne"), |x, y| x < y),
        ("ne_is_0", nested("ne", "eq"), |x, y| x == y),
        ("ne_is_not_0", nested("ne", "ne"), |x, y| x != y),
        ("moved_eq_7", moved("eq", 7), |x, _| x + 85 == 7),
        ("moved_ne_7", moved("ne", 7), |x, _| x + 85 != 7),
        ("moved_eq_0", moved("eq", 0), |x, _| x + 85 == 0),
        ("moved_ne_0", moved("ne", 0), |x, _| x + 85 != 0),
    ];
    let functions = cases.iter().map(|(name, text, _)| function(name, text));
    let functions: String = functions.collect();
    let ir = format!("@memory = global i32 0\n{functions}");
    let mut failures = vec![];
    for level in ["-O0", "-O2"] {
        let arguments = [level, "-verify-machineinstrs"];
        let name = format!("opposites{level}.ll");
        let program = run::compile(tools, &name, &ir, &arguments, &[]);
        let mut caller = program.caller();
        for (name, _, expected) in &cases {
            for [x, y] in [[1, 2], [2, 1], [3, 3], [-1, 1], [-78, 0], [-85, 0]] {
                let found = run::call(&program, &mut caller, name, &[x as u32, y as u32])[0];
                if found != u32::from(expected(x, y)) {
                    failures.push(format!("{level}: {name}({x}, {y}) = {found}"));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));

    if isa == "toyshort" {
        let input = tools.path("opposites-O0.ll");
        let run = tools.llc(&["-O0", "-stop-after=branch-relaxation", "-o", "-"], &input);
        run.succeeded();
        let functions: Vec<_> = run.output.split("\nname:").skip(1).collect();
        for (name, rule) in [
            ("lts_is_0", "branch_lts_is_0"),
            ("ges_is_not_0", "branch_ges_is_not_0"),
            ("ne_is_0", "branch_ne_is_0"),
            ("moved_eq_7", "branch_moved_eq"),
            ("moved_eq_0", "branch_moved_ne"),
            ("moved_ne_0", "branch_moved_eq"),
        ] {
            let function = functions.iter().find(|f| {
                let first = f.lines().next().unwrap();
                first.trim() == name
            });
            let rules = numbers.all_in(function.unwrap());
            assert!(rules.contains(&rule), "{name}: {}", run.output);
        }
    }
    // No program has a branch without any operand besides the label.
    if isa == "rv32im" {
        let (opcode, number) = numbers.of("branch_sp_is_0");
        let mir = format!(
            "---\nname: f\nbody: |\n  bb.0:\n    successors: %bb.1, %bb.2\n    \
             {opcode} {number}, %bb.1, implicit $r_sp\n    JUMP %bb.2\n  bb.1:\n    successors: %bb.2\n    \
             $r_a0 = COPY $r_a1\n  bb.2:\n    KILL $r_a0\n...\n"
        );
        let input = tools.write("opposite.mir", &mir);
        let run = tools.llc(&["-run-pass=branch-folder", "-o", "-"], &input);
        run.succeeded();
        let mut lines = run.output.lines();
        let turned = lines.find_map(|line| Some((numbers.rule_in(line)?.0, line)));
        let (rule, line) = turned.unwrap();
        assert_eq!(rule, "branch_sp_is_not_0", "{}", run.output);
        assert!(line.contains(", %bb.2"), "{}", run.output);
    }
}

/// Turns a branch with each comparison around, and runs it. Rules for opposite conditions
/// mostly have the same pseudo-instruction, so only the number of the rule says which one
/// it is. If LLVM kept the old number, the program would do the opposite, without an error.
pub fn check_turned(isa: &str, model: &TargetModel, tools: &Tools) {
    type Comparison = (&'static str, fn(i32, i32) -> bool);
    let comparisons: [Comparison; 10] = [
        ("eq", |x, y| x == y),
        ("ne", |x, y| x != y),
        ("slt", |x, y| x < y),
        ("sle", |x, y| x <= y),
        ("sgt", |x, y| x > y),
        ("sge", |x, y| x >= y),
        ("ult", |x, y| (x as u32) < y as u32),
        ("ule", |x, y| x as u32 <= y as u32),
        ("ugt", |x, y| x as u32 > y as u32),
        ("uge", |x, y| x as u32 >= y as u32),
    ];
    let mut ir = "@memory = global i32 0\n".to_owned();
    let stores = "  store volatile i32 %x, ptr @memory\n".repeat(200);
    for (name, _) in &comparisons {
        for (kind, right) in [("register", "%y"), ("constant", "3")] {
            write!(
                ir,
                "define i32 @{name}_{kind}(i32 %x, i32 %y) {{\n  \
                 %c = icmp {name} i32 %x, {right}\n  \
                 br i1 %c, label %far, label %near\nnear:\n{stores}  ret i32 2\n\
                 far:\n  ret i32 1\n}}\n"
            )
            .unwrap();
        }
    }
    let reach = format!("-{}-test-reach=256", model.names.triple);
    let numbers = RuleNumbers::get(isa, model);
    let mut turned = 0;
    for level in ["-O0", "-O2"] {
        let arguments = [level, "-verify-machineinstrs", &reach];
        let name = format!("turned{level}.ll");
        let program = run::compile(tools, &name, &ir, &arguments, &[]);
        let mut caller = program.caller();
        for (name, expected) in &comparisons {
            for [x, y] in [[1, 3], [3, 1], [3, 3], [-1, 3], [3, -1], [-2, -1]] {
                for (kind, right) in [("register", y), ("constant", 3)] {
                    let name = format!("{name}_{kind}");
                    let found = run::call(&program, &mut caller, &name, &[x as u32, y as u32]);
                    let expected = if expected(x, right) { 1 } else { 2 };
                    assert_eq!(found[0], expected, "{level}: {name}({x}, {y})");
                }
            }
        }
        let input = tools.path(&name);
        let branches = |place: &str| {
            let place = format!("-stop-{place}=branch-relaxation");
            let run = tools.llc(&[&arguments[..], &[&place, "-o", "-"]].concat(), &input);
            run.succeeded();
            let lines = run.output.lines();
            let rules = lines.filter_map(|line| numbers.rule_in(line));
            let rules = rules.map(|(rule, opcode)| (rule.to_owned(), opcode.to_owned()));
            rules.collect::<Vec<_>>()
        };
        let (before, after) = (branches("before"), branches("after"));
        assert_eq!(before.len(), after.len());
        let pairs = before.iter().zip(&after);
        let only_number = pairs.filter(|(old, new)| old.0 != new.0 && old.1 == new.1);
        let count = only_number.count();
        println!(
            "{count} of {} branches changed only their number {level}",
            before.len()
        );
        turned += count;
    }
    // Otherwise the test would pass if LLVM turned nothing around. With optimization, it can
    // do that before the pass that this looks at.
    assert!(turned > 0 || rules::only_required());
}

/// A branch at its limit whose rule needs a copy, which is only inserted after LLVM has
/// measured the distances. Each store is one short instruction, so every distance occurs.
fn check_copies(numbers: &RuleNumbers, tools: &Tools) {
    let stores = 90..150;
    let functions = stores.clone().map(|count| {
        let stores = "  store volatile i32 %x, ptr %p\n".repeat(count);
        let condition = "  %s = add i32 %x, %y\n  %d = sub i32 %x, %y\n  \
                         %c = icmp eq i32 %s, %d\n";
        format!(
            "define i32 @forward{count}(i32 %x, i32 %y, ptr %p) {{\n{condition}\
             \x20 br i1 %c, label %far, label %near\nnear:\n{stores}  ret i32 2\n\
             far:\n  ret i32 1\n}}\n\
             define i32 @backward{count}(i32 %x, i32 %y, ptr %p) {{\n  br label %loop\n\
             loop:\n{stores}{condition}  br i1 %c, label %loop, label %end\n\
             end:\n  ret i32 2\n}}\n"
        )
    });
    let ir = format!("@memory = global i32 0\n{}", functions.collect::<String>());
    for level in ["-O0", "-O2"] {
        let arguments = [level, "-verify-machineinstrs"];
        let name = format!("branch-copies{level}.ll");
        let program = run::compile(tools, &name, &ir, &arguments, &[]);
        let memory = program.symbol("memory").unwrap();
        let mut caller = program.caller();
        for count in stores.clone() {
            // The loop would never end if the numbers were equal.
            for (kind, y, expected) in [("forward", 0, 1), ("forward", 1, 2), ("backward", 1, 2)] {
                let name = format!("{kind}{count}");
                let found = run::call(&program, &mut caller, &name, &[7, y, memory]);
                assert_eq!(found[0], expected, "{level}: {name}, {y}");
            }
        }
    }
    let input = tools.path("branch-copies-O2.ll");
    let run = tools.llc(&["-O2", "-stop-after=branch-relaxation", "-o", "-"], &input);
    run.succeeded();
    let rules = numbers.all_in(&run.output);
    assert!(
        rules.contains(&"branch_sum_is_difference"),
        "{}",
        run.output
    );
}

/// The kinds of functions in [`check_sharing`]: a branch forward, one backward, and one
/// forward over other branches.
const KINDS: [&str; 3] = ["forward", "backward", "over_branches"];

/// Branches at their limits whose rules share a pseudo-instruction, but have different
/// sizes, and some whose opposite has another pseudo-instruction. Each store is one short
/// instruction, so every distance occurs.
fn check_sharing(numbers: &RuleNumbers, tools: &Tools) {
    let [short, long] = SHARING.map(|rule| numbers.of(rule).0);
    assert_eq!(short, long);
    let [plain, other] = NOT_SHARING.map(|rule| numbers.of(rule).0);
    assert_ne!(plain, other);

    let mut ir = "@memory = global i32 0\n".to_owned();
    let mut cases = vec![];
    let store = "  store volatile i32 %x, ptr %p\n";
    // LLVM can turn these around too, and all are between the first one and its target.
    let others = (0..8).map(|i| {
        format!(
            "  %c{i} = icmp ne i32 %sum, {}\n  br i1 %c{i}, label %next{i}, label %store{i}\n\
             store{i}:\n{store}  br label %next{i}\nnext{i}:\n",
            20 + i
        )
    });
    let others: String = others.collect();
    for number in [80, 81] {
        for comparison in ["eq", "ne"] {
            for count in 80..150 {
                let condition = format!(
                    "  %sum = add i32 %x, {number}\n  %c = icmp {comparison} i32 %sum, 5\n"
                );
                for kind in KINDS {
                    let name = format!("{kind}_{number}_{comparison}_{count}");
                    let start = format!("define i32 @{name}(i32 %x, ptr %p) {{\n");
                    let (between, count) = match kind {
                        "over_branches" => (&*others, count - 60),
                        _ => ("", count),
                    };
                    let stores = store.repeat(count);
                    ir += &match kind {
                        "backward" => format!(
                            "{start}  br label %loop\nloop:\n{stores}{condition}  \
                             br i1 %c, label %loop, label %end\nend:\n  ret i32 2\n}}\n"
                        ),
                        _ => format!(
                            "{start}{condition}  br i1 %c, label %far, label %near\n\
                             near:\n{between}{stores}  ret i32 2\nfar:\n  ret i32 1\n}}\n"
                        ),
                    };
                    cases.push((name, kind, number, comparison));
                }
            }
        }
    }
    for level in ["-O0", "-O2"] {
        let file = format!("sharing{level}.ll");
        let arguments = [level, "-verify-machineinstrs"];
        let program = run::compile(tools, &file, &ir, &arguments, &[]);
        let memory = program.symbol("memory").unwrap();
        let mut caller = program.caller();
        for (name, kind, number, comparison) in &cases {
            // The sum is 5, then something else, and then a number that the longer rule
            // compares with before the right one.
            for sum in [5, 87, 1] {
                let branches = (sum == 5) == (*comparison == "eq");
                // This loop would never end.
                if branches && *kind == "backward" {
                    continue;
                }
                let x = (sum - number) as u32;
                let found = run::call(&program, &mut caller, name, &[x, memory]);
                let expected = if branches { 1 } else { 2 };
                assert_eq!(found[0], expected, "{level}: {name}, sum {sum}");
            }
        }
        let run = tools.llc(
            &[level, "-stop-after=branch-relaxation", "-o", "-"],
            &tools.path(&file),
        );
        run.succeeded();
        let used = numbers.all_in(&run.output);
        for rule in SHARING.iter().chain(&NOT_SHARING) {
            assert!(used.contains(rule), "{level}: {rule} is not used");
        }
    }
}

/// Words whose loads are before the common target of many long jumps. The code
/// that restores registers for these jumps comes between a load and its word.
fn check_words(tools: &Tools) {
    for (cases, terms) in [(40, 6), (60, 3), (80, 3)] {
        let mut code = "double f(double x) {\ndouble t;\nswitch ((int)x) {\n".to_owned();
        for case in 0..cases {
            let polynomial = (0..terms).fold(format!("0.{}e-14", 1591 + case * 37), |rest, i| {
                let digits = 71234 - case * 311 - i * 997;
                format!("(0.{digits}e-{} + {rest} * t)", 3 + 2 * i)
            });
            let odd = 2 * case + 1;
            writeln!(code, "case {case}: t = 2 * x - {odd}; return {polynomial};").unwrap();
        }
        code += "}\nreturn 1;\n}\n";
        let file = tools.write(&format!("words{cases}.c"), &code);
        for level in ["-O1", "-O2"] {
            let object = run::compile_file(tools, &format!("far{level}-"), &file, &[level]);
            object.unwrap_or_else(|error| panic!("{cases} cases {level}: {error}"));
        }
    }
}

/// A word that has to be placed at each possible distance from a conditional branch to
/// the next block and a jump. Between these two blocks, the words need no jump around them.
/// A second jump would hide the first from LLVM, which then leaves it out of range.
pub fn check_words_after_jumps(model: &TargetModel, tools: &Tools) {
    // No load of a word reaches over more stores. The words fit at the end of a block at
    // more than eight counts in a row.
    let counts = (0..1100).step_by(8);
    let store = "  store volatile i32 %x, ptr %p\n";
    let functions = counts.clone().map(|count| {
        format!(
            "define i32 @f{count}(i32 %x, i32 %y, ptr %p) {{\n\
             \x20 store volatile i32 %x, ptr @memory\n{}  %c = icmp ult i32 %x, %y\n  \
             br i1 %c, label %next, label %far\nnext:\n{}  ret i32 2\n\
             far:\n  store volatile i32 %y, ptr %p\n  ret i32 1\n}}\n",
            store.repeat(count),
            store.repeat(150),
        )
    });
    let functions: String = functions.collect();
    let ir = format!("@memory = global i32 0\n@other = global i32 0\n{functions}");
    let reach = format!("-{}-test-reach=256", model.names.triple);
    for level in ["-O0", "-O2"] {
        let arguments = [level, "-verify-machineinstrs", &reach];
        let program = run::compile(tools, &format!("after{level}.ll"), &ir, &arguments, &[]);
        let other = program.symbol("other").unwrap();
        let mut caller = program.caller();
        for count in counts.clone() {
            for (x, y, expected) in [(1, 2, 2), (2, 1, 1)] {
                let found = run::call(&program, &mut caller, &format!("f{count}"), &[x, y, other]);
                assert_eq!(found[0], expected, "{level}: {count} stores, {x} < {y}");
            }
        }
    }
}

pub fn check(isa: &str, model: &TargetModel, tools: &Tools) {
    check_words(tools);
    if isa == "toyshort" {
        check_copies(RuleNumbers::get(isa, model), tools);
    }
    if rules::has_test_rules(isa) {
        check_sharing(RuleNumbers::get(isa, model), tools);
    }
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
            run::compile(tools, &name, &ir, &arguments, &[])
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

/// LLVM turns a branch around only with a rule that applies to its constant. The rule
/// that applies only to 0 comes first.
pub fn check_opposite_condition(isa: &str, model: &TargetModel, tools: &Tools) {
    if !rules::has_test_rules(isa) {
        println!("only {} has a rule for this", test_rules::ISA);
        return;
    }
    let numbers = RuleNumbers::get(isa, model);
    let (forward, number) = numbers.of(FORWARD);
    let argument = model
        .abi
        .registers
        .roles
        .iter()
        .find(|role| model.is_allocatable(role.register))
        .unwrap();
    let argument = emit::names::register(argument).to_lowercase();
    let base = base_rules(model);
    let rule = base.rules.iter().find(|rule| rule.name == FORWARD).unwrap();
    // CMPI writes flags. MIR needs the pseudo's implicit definitions too.
    let defs: String = rule
        .sequence(model)
        .defs
        .into_iter()
        .map(|reg| {
            let reg = emit::names::register_of(model, reg).unwrap().to_lowercase();
            format!(", implicit-def ${reg}")
        })
        .collect();
    for (c, expected) in [(0, CONDITIONAL), (1, OPPOSITE)] {
        // 512 bytes is outside the conditional branch's reach but inside
        // the jump's reach. The pass must reverse EQ to branch to bb.1.
        let mir = format!(
            "---\nname: branch\ntracksRegLiveness: true\nselected: true\nbody: |\n\
             \x20 bb.0:\n    successors: %bb.1, %bb.2\n    liveins: ${argument}\n\
             \x20   {forward} ${argument}, {number}, {c}, %bb.2{defs}\n    JUMP %bb.1\n\
             \x20 bb.1:\n    RETURN\n\
             \x20 bb.2 (align 512):\n    RETURN\n...\n"
        );
        let input = tools.write(&format!("opposite-branch-{c}.mir"), &mir);
        let run = tools.llc(&["-run-pass=branch-relaxation", "-o", "-"], &input);
        run.succeeded();
        let found = numbers.all_in(&run.output);
        assert_eq!(found, [expected], "c={c}\n{}", run.output);
    }
}
