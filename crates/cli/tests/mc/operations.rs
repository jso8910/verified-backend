//! Compiles LLVM's special integer operations, such as `G_CTLZ`, runs them in
//! the simulator, and compares the results with the meanings in `crates/rules`.
//!
//! If the target has no rule for an operation, this compares the meaning with
//! LLVM's own code for it. Else it tests the path through the rule. Neither says
//! whether a meaning is right if LLVM's code has the same mistake.
use std::{collections::BTreeMap, fmt::Write, path::Path, slice};

use model::TargetModel;
use rand::{RngExt, SeedableRng, rngs::StdRng, seq::IndexedRandom};
use rules::{
    Node,
    operation::{Binary, OPERATIONS, Operation, Ternary},
};

use crate::{codegen::assert_error, rules as rule_file, run, tools::Tools};

/// Zero, distances up to 32 and more, and the limits of numbers.
const SPECIAL: [u32; 16] = [
    0,
    1,
    2,
    7,
    8,
    16,
    24,
    31,
    32,
    33,
    64,
    0xff,
    i32::MAX as u32,
    i32::MIN as u32,
    i32::MIN as u32 + 1,
    u32::MAX,
];
/// Whether LLVM cannot write the operation with others. It has no way to compile
/// it without a rule for any operands, and never makes one then.
fn needs_rule(operation: Operation) -> bool {
    matches!(
        operation,
        Operation::Binary(
            Binary::AverageFloorUnsigned
                | Binary::AverageFloorSigned
                | Binary::AverageCeilUnsigned
                | Binary::AverageCeilSigned
                | Binary::MulCarryless
        ) | Operation::Ternary(Ternary::ExtractUnsigned | Ternary::ExtractSigned)
    )
}

/// A function that does one operation. Some operands are constants.
struct Function {
    name: String,
    operation: Operation,
    constants: Vec<Option<u32>>,
}

/// Functions with every choice of operands that are constants, except all of
/// them, and all special numbers for each. LLVM calculates with constants alone
/// before it makes generic code.
fn functions(operation: Operation, rng: &mut StdRng) -> Vec<Function> {
    let count = operation.operands();
    let mut functions = vec![];
    for chosen in 0..(1 << count) - 1 {
        let numbers = match chosen {
            0 => 1,
            _ => SPECIAL.len(),
        };
        for number in 0..numbers {
            let constants = (0..count).map(|operand| {
                // The first chosen operand gets every number.
                let is_first = chosen & ((1 << operand) - 1) == 0;
                (chosen >> operand & 1 == 1).then(|| match is_first {
                    true => SPECIAL[number],
                    false => *SPECIAL.choose(rng).unwrap(),
                })
            });
            functions.push(Function {
                name: format!("{}_{chosen}_{number}", operation.name()),
                operation,
                constants: constants.collect(),
            });
        }
    }
    functions
}

/// The functions as LLVM's generic machine code. No LLVM IR makes some of the
/// operations, so another intrinsic function with as many operands stands for
/// each one, and its operation is replaced.
fn generic_code(tools: &Tools, name: &str, functions: &[(&str, Function)]) -> String {
    let mut ir = String::new();
    for (_, function) in functions {
        let operands = function.constants.iter().zip(["%a", "%b", "%c"]);
        let operands = operands.map(|(constant, register)| match constant {
            Some(constant) => format!("i32 {}", *constant as i32),
            None => format!("i32 {register}"),
        });
        let operands: Vec<_> = operands.collect();
        writeln!(
            ir,
            "define i32 @{}(i32 %a, i32 %b, i32 %c) {{\n  \
             %r = call i32 @llvm.{}.i32({})\n  ret i32 %r\n}}",
            function.name,
            ["bswap", "umin", "fshl"][operands.len() - 1],
            operands.join(", ")
        )
        .unwrap();
    }
    let input = tools.write(&format!("{name}.ll"), &ir);
    // Without optimization, so that no pass before changes a function.
    let run = tools.llc(&["-O0", "-stop-after=irtranslator", "-o", "-"], &input);
    run.succeeded();
    let mut opcodes = functions.iter().map(|(opcode, _)| *opcode);
    let lines = run.output.lines().map(|line| {
        for stand_in in ["= G_BSWAP ", "= G_UMIN ", "= G_FSHL "] {
            if line.contains(stand_in) {
                let opcode = opcodes.next().expect("each function has one");
                return line.replace(stand_in, &format!("= {opcode} ")) + "\n";
            }
        }
        format!("{line}\n")
    });
    let code = lines.collect();
    assert_eq!(opcodes.next(), None, "a function lost its operation");
    code
}

/// Runs a function on special and random operands. Returns how often the result
/// was defined.
fn compare(
    program: &sim::Program,
    caller: &mut sim::Caller,
    function: &Function,
    rng: &mut StdRng,
) -> usize {
    let mut inputs: Vec<[u32; 3]> = vec![];
    // There are many functions with constants, so each gets fewer inputs.
    let has_constants = function.constants.iter().any(Option::is_some);
    for a in SPECIAL {
        let seconds = match has_constants {
            true => slice::from_ref(SPECIAL.choose(rng).unwrap()),
            false => &SPECIAL[..],
        };
        inputs.extend(
            seconds
                .iter()
                .map(|b| [a, *b, *SPECIAL.choose(rng).unwrap()]),
        );
    }
    for _ in 0..if has_constants { 4 } else { 200 } {
        inputs.push([rng.random(), rng.random(), rng.random()]);
        // Distances and parts of a number that exist.
        let part = [rng.random_range(0..33), rng.random_range(0..33)];
        inputs.push([rng.random(), part[0], part[1]]);
    }
    let mut defined = 0;
    for input in inputs {
        let operands = function.constants.iter().zip(input);
        let operands: Vec<_> = operands.map(|(c, value)| c.unwrap_or(value)).collect();
        let Some(expected) = function.operation.calculate(&operands).unwrap() else {
            continue;
        };
        let found = run::call(program, caller, &function.name, &input);
        let name = &function.name;
        assert_eq!(found[0], expected, "{name}: {operands:x?}");
        defined += 1;
    }
    defined
}

pub fn check(isa: &str, model: &TargetModel, tools: &Tools) {
    let set = rule_file::read(isa, model);
    let has_rule = |operation: Operation| {
        set.rules.iter().any(|rule| {
            let is_same = matches!(&rule.pattern, Node::Operation(found, _) if *found == operation);
            is_same && rule.is_general()
        })
    };
    // The basic operations always need a rule, and other tests cover them.
    let special = OPERATIONS.iter().filter_map(|(name, operation, opcode)| {
        let is_basic = matches!(
            name,
            &"add" | &"sub" | &"and" | &"or" | &"xor" | &"shl" | &"shru" | &"shrs"
        );
        opcode
            .filter(|_| !is_basic)
            .map(|opcode| (opcode, *operation))
    });
    let mut rng = StdRng::seed_from_u64(16);
    let mut all = vec![];
    let mut by_rule = BTreeMap::new();
    for (opcode, operation) in special {
        let functions = functions(operation, &mut rng);
        if !has_rule(operation) && needs_rule(operation) {
            let functions = functions.into_iter().take(1);
            let functions: Vec<_> = functions.map(|function| (opcode, function)).collect();
            let code = generic_code(tools, "no-rule", &functions);
            let input = tools.write("no-rule.mir", &code);
            let run = tools.llc(&["-start-after=irtranslator", "-o", "-"], &input);
            assert_error(&run, "unable to legalize instruction: ");
            assert_error(&run, &format!(" = {opcode} "));
            continue;
        }
        by_rule.insert(opcode, has_rule(operation));
        all.extend(functions.into_iter().map(|function| (opcode, function)));
    }

    // An operation stays after the legalizer exactly if a rule selects it.
    let code = generic_code(tools, "operations", &all);
    let input = tools.write("operations-generic.mir", &code);
    let stages = ["-O0", "-start-after=irtranslator", "-stop-after=legalizer"];
    let run = tools.llc(&[&stages[..], &["-o", "-"]].concat(), &input);
    run.succeeded();
    for (opcode, has_rule) in &by_rule {
        let stays = run.output.contains(&format!("= {opcode} "));
        assert_eq!(stays, *has_rule, "{opcode}");
    }

    let library = run::library(tools, "operations-", &[]);
    for level in ["-O0", "-O2"] {
        let name = format!("operations{level}.mir");
        let arguments = [level, "-start-after=irtranslator", "-verify-machineinstrs"];
        let program = run::compile(model, tools, &name, &code, &arguments, &library);
        let mut caller = program.caller();
        let mut defined = BTreeMap::new();
        for (opcode, function) in &all {
            *defined.entry(opcode).or_insert(0) +=
                compare(&program, &mut caller, function, &mut rng);
        }
        for (opcode, count) in defined {
            assert!(count > 200, "{opcode} had only {count} defined results");
        }
    }
    let names = |wanted: bool| {
        let names = by_rule.iter().filter(|(_, has_rule)| **has_rule == wanted);
        names.map(|(name, _)| *name).collect::<Vec<_>>().join(" ")
    };
    check_instructions(isa, tools);
    println!("the same as their meaning with a rule: {}", names(true));
    println!("the same as their meaning without a rule: {}", names(false));
}

/// Checks that C code uses the instruction of a rule. `run::check_programs` tests
/// that the same functions give the right results.
fn check_instructions(isa: &str, tools: &Tools) {
    let expected: &[(&str, &str)] = match isa {
        "or1k" => &[
            ("rotate_right", "l.ror"),
            ("rotate_left_by_7", "l.rori"),
            ("leading_zeros", "l.fl1"),
        ],
        "lanai" => &[
            ("count_ones", "popc"),
            ("leading_zeros", "leadz"),
            ("trailing_zeros", "trailz"),
        ],
        _ => return,
    };
    let program = Path::new(run::PROGRAMS).join("operations.c");
    let options = ["-std=gnu17", "-ffreestanding", "-O2", "-S", "-o", "-"];
    let run = tools.clang(&options, &program);
    run.succeeded();
    for (function, instruction) in expected {
        let start = run.output.split_once(&format!("\n{function}:"));
        let (_, rest) = start.expect("the program has this function");
        let (code, _) = rest.split_once(".Lfunc_end").expect("it has an end");
        let mut mnemonics = code
            .lines()
            .filter_map(|line| line.split_whitespace().next());
        assert!(mnemonics.any(|m| m == *instruction), "{function}:{code}");
    }
}

/// Runs two saturating shifts with an `and`, `or` or `xor` in between. LLVM 23 has
/// a wrong combining rule for them, which Combiner.cpp avoids.
pub fn check_saturating_shifts(model: &TargetModel, tools: &Tools) {
    let unsigned = |a: u32, amount: u32| u32::try_from(u64::from(a) << amount).unwrap_or(u32::MAX);
    let signed = |a: u32, amount: u32| {
        let wide = i64::from(a as i32) << amount;
        wide.clamp(i32::MIN.into(), i32::MAX.into()) as u32
    };
    let shifts: [(&str, &dyn Fn(u32, u32) -> u32); 2] = [("ushl", &unsigned), ("sshl", &signed)];
    let logic: [(&str, fn(u32, u32) -> u32); 3] = [
        ("and", |a, b| a & b),
        ("or", |a, b| a | b),
        ("xor", |a, b| a ^ b),
    ];
    let amounts = [(1, 1), (2, 5), (15, 16)];
    let mut code = String::new();
    let mut functions = vec![];
    for (shift, shifted) in shifts {
        for (operation, combined) in logic {
            for (first, second) in amounts {
                let name = format!("{shift}_{operation}_{first}_{second}");
                writeln!(
                    code,
                    "define i32 @{name}(i32 %x, i32 %y) {{\n  \
                     %a = call i32 @llvm.{shift}.sat.i32(i32 %x, i32 {first})\n  \
                     %b = {operation} i32 %a, %y\n  \
                     %c = call i32 @llvm.{shift}.sat.i32(i32 %b, i32 {second})\n  \
                     ret i32 %c\n}}"
                )
                .unwrap();
                let expected = move |x, y| shifted(combined(shifted(x, first), y), second);
                functions.push((name, expected));
            }
        }
    }
    let mut rng = StdRng::seed_from_u64(18);
    let library = run::library(tools, "saturating-shifts-", &[]);
    for level in ["-O0", "-O2"] {
        let name = format!("saturating-shifts{level}.ll");
        let arguments = [level, "-verify-machineinstrs"];
        let program = run::compile(model, tools, &name, &code, &arguments, &library);
        let mut caller = program.caller();
        let mut call = |name: &str, x, y| run::call(&program, &mut caller, name, &[x, y])[0];
        // LLVM's rule gives 0 for both.
        assert_eq!(call("ushl_xor_1_1", 1 << 30, (1 << 31) + 1), 2);
        assert_eq!(call("sshl_xor_1_1", 1 << 30, (1 << 31) - 2), 2);
        for (name, expected) in &functions {
            let mut inputs: Vec<[u32; 2]> = vec![];
            for x in SPECIAL {
                inputs.extend(SPECIAL.map(|y| [x, y]));
            }
            // Small numbers too, because large ones nearly always saturate.
            for _ in 0..200 {
                inputs.push([0; 2].map(|_| rng.random::<u32>() >> rng.random_range(0..32)));
            }
            for [x, y] in inputs {
                assert_eq!(call(name, x, y), expected(x, y), "{name}: {x:#x}, {y:#x}");
            }
        }
    }
}

/// Checks LLVM's operations on fixed-point numbers, which rules do not have. LLVM
/// can write the two plain multiplications with others, up to 32 bits. The rest must be an error
/// about the program, not one that looks like a crash of the compiler.
pub fn check_fixed_point(model: &TargetModel, tools: &Tools) {
    let function = |name: &str, intrinsic: &str, bits: u32, scale: u32| {
        format!(
            "define i{bits} @{name}(i{bits} %a, i{bits} %b) {{\n  \
             %r = call i{bits} @llvm.{intrinsic}.i{bits}(i{bits} %a, i{bits} %b, i32 {scale})\n  \
             ret i{bits} %r\n}}\n"
        )
    };
    let unsupported = [
        ("smul.fix", 64, "G_SMULFIX"),
        ("umul.fix", 64, "G_UMULFIX"),
        ("smul.fix.sat", 32, "G_SMULFIXSAT"),
        ("umul.fix.sat", 32, "G_UMULFIXSAT"),
        ("sdiv.fix", 32, "G_SDIVFIX"),
        ("udiv.fix", 32, "G_UDIVFIX"),
        ("sdiv.fix.sat", 32, "G_SDIVFIXSAT"),
        ("udiv.fix.sat", 32, "G_UDIVFIXSAT"),
    ];
    for (intrinsic, bits, opcode) in unsupported {
        let input = tools.write("fixed-point.ll", &function("f", intrinsic, bits, 15));
        let output = tools.path("fixed-point.o");
        let message = format!("the fixed-point operation {opcode} is not supported");
        for level in ["-O0", "-O2"] {
            let arguments = [level, "-c", "-o", output.to_str().unwrap()];
            let run = tools.clang(&arguments, &input);
            assert_error(&run, &message);
            let is_crash = run.errors.contains("submit a bug report");
            assert!(!is_crash, "{}", run.errors);
        }
    }

    // An unsigned number can be only a fraction.
    let multiplications = [
        ("smul.fix", true, 32, [0, 1, 15, 16, 31].as_slice()),
        ("umul.fix", false, 32, &[0, 1, 15, 16, 31, 32]),
        ("smul.fix", true, 8, &[0, 1, 4, 7]),
        ("umul.fix", false, 8, &[0, 1, 4, 7, 8]),
        ("smul.fix", true, 16, &[0, 1, 8, 15]),
        ("umul.fix", false, 16, &[0, 1, 8, 15, 16]),
    ];
    let mut functions = vec![];
    let mut code = String::new();
    for (intrinsic, is_signed, bits, scales) in multiplications {
        for scale in scales {
            let name = format!("f{}", functions.len());
            code += &function(&name, intrinsic, bits, *scale);
            functions.push((name, is_signed, 32 - bits, *scale));
        }
    }
    let mut rng = StdRng::seed_from_u64(17);
    let library = run::library(tools, "fixed-point-", &[]);
    for level in ["-O0", "-O2"] {
        let name = format!("fixed-point{level}.ll");
        let arguments = [level, "-verify-machineinstrs"];
        let program = run::compile(model, tools, &name, &code, &arguments, &library);
        let mut caller = program.caller();
        for (name, is_signed, unused, scale) in &functions {
            let mut inputs: Vec<[u32; 2]> = vec![];
            for a in SPECIAL {
                inputs.extend(SPECIAL.map(|b| [a, b]));
            }
            for _ in 0..1000 {
                // Numbers of all sizes, because large ones often overflow.
                inputs.push([0; 2].map(|_| rng.random::<u32>() >> rng.random_range(0..32)));
                inputs
                    .push([0; 2].map(|_| (rng.random::<i32>() >> rng.random_range(0..32)) as u32));
            }
            let mut defined = 0;
            for input in inputs {
                let value = |word: u32| match is_signed {
                    true => i128::from((word as i32) << unused >> unused),
                    false => i128::from(word << unused >> unused),
                };
                let product = value(input[0]) * value(input[1]);
                let below = product >> scale;
                let above = below + i128::from(below << scale != product);
                // The result is undefined if it does not fit. LLVM leaves the
                // direction of rounding open.
                if [below, above].iter().any(|r| value(*r as u32) != *r) {
                    continue;
                }
                defined += 1;
                let found = value(run::call(&program, &mut caller, name, &input)[0]);
                let is_right = found == below || found == above;
                assert!(is_right, "{name}, scale {scale}: {input:x?} gives {found}");
            }
            assert!(defined > 200, "{name} had only {defined} defined results");
        }
    }
    println!("fixed-point multiplications give the right results, and the rest are errors");
}
