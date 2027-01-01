//! Checks which registers the compiler marks as dead. LLVM may only move an
//! instruction that writes flags if they are.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
};

use emit::names;
use isa_abi::Abi;
use model::TargetModel;

use crate::{codegen::fixture, rules::only_required, run, tools::Tools};

/// What the audit knows about a basic block.
#[derive(Default)]
struct Block<'a> {
    number: &'a str,
    successors: Vec<&'a str>,
    live_ins: Vec<&'a str>,
    /// The flags that have a value here, from this block or as live-ins. A call leaves none.
    valued: BTreeSet<&'a str>,
    /// The last write of each flag by a rule that nobody has read yet, and whether it is
    /// marked.
    open: BTreeMap<&'a str, (&'a str, bool)>,
}

/// What an instruction does after it has read its operands.
struct Effects<'a> {
    line: &'a str,
    /// The compiler's own jumps and calls are no rules.
    is_rule: bool,
    /// A call can change every flag.
    is_call: bool,
    /// The flags that it writes, and whether they are marked as dead.
    writes: Vec<(&'a str, bool)>,
}

impl<'a> Block<'a> {
    fn apply(&mut self, effects: Effects<'a>, problems: &mut Vec<String>) {
        if effects.is_call {
            self.valued.clear();
            for (register, (write, is_dead)) in std::mem::take(&mut self.open) {
                if !is_dead {
                    problems.push(format!("nobody reads {register}: {}", write.trim()));
                }
            }
        }
        for (register, is_dead) in effects.writes {
            self.valued.insert(register);
            if let Some((write, false)) = self.open.remove(register) {
                problems.push(format!("nobody reads {register}: {}", write.trim()));
            }
            if effects.is_rule {
                self.open.insert(register, (effects.line, is_dead));
            }
        }
    }
}

/// The number of the block that a text such as `%bb.2(0x40000000)` begins with.
fn block_number(text: &str) -> Option<&str> {
    let number = text.trim_start_matches('%').strip_prefix("bb.")?;
    let end = number.find(|c: char| !c.is_ascii_digit());
    Some(&number[..end.unwrap_or(number.len())])
}

/// The mistakes at the ends of a function's blocks. Whoever reads a flag of another block
/// has it as a live-in, and then every block before must leave a value there.
fn wrong_ends(blocks: &[Block], flags: &BTreeSet<&str>, problems: &mut Vec<String>) {
    for (index, block) in blocks.iter().enumerate() {
        for flag in block.live_ins.iter().filter(|name| flags.contains(*name)) {
            let mut before = blocks.iter();
            let without = before.find(|other| {
                other.successors.contains(&block.number) && !other.valued.contains(flag)
            });
            let from = match without {
                Some(other) => format!("bb.{}", other.number),
                // The caller gives no flags to a function.
                None if index == 0 => "the caller".into(),
                None => continue,
            };
            let number = block.number;
            problems.push(format!(
                "bb.{number} needs {flag}, but {from} gives it no value"
            ));
        }
        for (register, (write, is_dead)) in &block.open {
            let mut others = blocks.iter();
            let reader = others.find(|other| {
                block.successors.contains(&other.number) && other.live_ins.contains(register)
            });
            let write = write.trim();
            match reader {
                Some(reader) if *is_dead => problems.push(format!(
                    "bb.{} needs {register}, which is marked as dead: {write}",
                    reader.number
                )),
                None if !is_dead => problems.push(format!("nobody reads {register}: {write}")),
                _ => {}
            }
        }
    }
}

/// The mistakes in machine code that LLVM printed. Every flag and every
/// hard-wired register that a rule writes must be marked as dead exactly if
/// nobody reads it before the next write, and every flag must have a value where
/// something reads it.
pub fn wrong_marks(abi: &Abi, printed: &str) -> Vec<String> {
    let registers = &abi.registers;
    // Whether a register is hard-wired, by its name in the text.
    let watched: BTreeMap<String, bool> = registers
        .roles
        .iter()
        .map(|role| {
            let name = format!("${}", names::register(role).to_ascii_lowercase());
            let is_constant = registers.constant(role.register).is_some();
            (name, is_constant, role.register.width)
        })
        .filter(|(_, is_constant, width)| *is_constant || *width == 1)
        .map(|(name, is_constant, _)| (name, is_constant))
        .collect();
    let flags = watched.iter().filter(|(_, is_constant)| !**is_constant);
    let flags: BTreeSet<&str> = flags.map(|(name, _)| &**name).collect();
    let mut problems = vec![];
    let mut blocks: Vec<Block> = vec![];
    // A jump or call whose delay slot comes next, in braces.
    let mut waiting: Option<Effects> = None;
    for line in printed.lines().chain(["# End"]) {
        if line.starts_with("# ") {
            wrong_ends(&blocks, &flags, &mut problems);
            blocks.clear();
        }
        if let Some(number) = block_number(line) {
            blocks.push(Block {
                number,
                ..Block::default()
            });
            continue;
        }
        let Some(block) = blocks.last_mut() else {
            continue;
        };
        if let Some(registers) = line.trim().strip_prefix("liveins: ") {
            block.live_ins.extend(registers.split(", "));
            block.valued.extend(&block.live_ins);
            continue;
        }
        if let Some(others) = line.trim().strip_prefix("successors: ") {
            let others = others.split(", ").filter_map(block_number);
            block.successors.extend(others);
            continue;
        }
        if line.trim() == "}" {
            // The instruction in the delay slot ran before the jump or call took effect.
            if let Some(effects) = waiting.take() {
                block.apply(effects, &mut problems);
            }
            continue;
        }
        // Without the memory that it accesses.
        let text = line.split(" :: ").next().unwrap();
        let (results, rest) = text.split_once(" = ").unwrap_or(("", text));
        let (opcode, rest) = match rest.trim().split_once(' ') {
            Some((opcode, rest)) => (opcode, rest),
            None => (rest.trim(), ""),
        };
        // `frame-setup` and others can come before the opcode.
        let mut words = [opcode].into_iter().chain(rest.split(' '));
        let is_rule = words.any(|word| word.starts_with("I_") || word.starts_with("P_"));
        let (mut reads, mut writes) = (vec![], vec![]);
        let results = results.split(", ").map(|operand| (operand, true));
        for (operand, is_result) in results.chain(rest.split(", ").map(|o| (o, false))) {
            let words: Vec<_> = operand.split_whitespace().collect();
            let register = words
                .iter()
                .find_map(|word| Some((*word, *watched.get(*word)?)));
            let Some((register, is_constant)) = register else {
                continue;
            };
            let is_dead = words.contains(&"dead");
            if !is_result && !words.contains(&"implicit-def") {
                if !is_constant && !words.contains(&"undef") {
                    reads.push(register);
                }
            } else if is_constant {
                if is_rule && !is_dead {
                    problems.push(format!("nobody can read {register}: {}", line.trim()));
                }
            } else {
                writes.push((register, is_dead));
            }
        }
        for register in reads {
            if let Some((write, true)) = block.open.remove(register) {
                problems.push(format!(
                    "{} reads {register}, which is marked as dead: {}",
                    line.trim(),
                    write.trim()
                ));
            }
            if !block.valued.contains(register) {
                problems.push(format!("{} reads {register} without a value", line.trim()));
            }
        }
        let effects = Effects {
            line,
            is_rule,
            // The mask names the registers that the call keeps.
            is_call: text.contains("<regmask "),
            writes,
        };
        if line.ends_with(" {") {
            waiting = Some(effects);
        } else {
            block.apply(effects, &mut problems);
        }
    }
    problems
}

/// The instructions of a block in LLVM's text, without the block's edges.
fn block<'a>(output: &'a str, function: &str, block: &str) -> Vec<&'a str> {
    let start = format!("\nname:            {function}\n");
    let (_, body) = output.split_once(&start).expect("is in the output");
    let mut lines = body.lines();
    let title = |line: &str| line.trim().starts_with("bb.") && line.contains(block);
    lines.find(|line| title(line)).expect("the block is there");
    lines
        .map(str::trim)
        .take_while(|line| !line.starts_with("bb.") && *line != "...")
        .filter(|line| !line.is_empty() && !line.starts_with("successors:"))
        .collect()
}

pub fn check(model: &TargetModel, tools: &Tools) {
    let input = fixture("unread.ll");
    let options = ["-O2", "-verify-machineinstrs"];
    let stop = ["-stop-after=early-machinelicm", "-o", "-"];
    let moved = tools.llc(&[&options[..], &stop].concat(), &input);
    moved.succeeded();
    let [inside, outside] =
        ["add_inside", "add_outside"].map(|name| block(&moved.output, name, "loop"));
    assert!(!outside.is_empty(), "{}", moved.output);
    assert_eq!(
        inside.len(),
        outside.len(),
        "the addition stays in the loop:\n{}",
        inside.join("\n")
    );

    let source = fs::read_to_string(&input).unwrap();
    let library = run::library(tools);
    for level in ["-O2", "-O0"] {
        let print = tools.print_stages();
        let printed = tools.llc(&[level, "-o", "-", &print[0], &print[1], &print[2]], &input);
        assert!(printed.success, "{}", printed.errors);
        let problems = wrong_marks(model.abi, &printed.errors);
        assert!(problems.is_empty(), "{level}: {}", problems.join("\n"));

        let arguments = [level, "-verify-machineinstrs"];
        let name = format!("unread{level}.ll");
        let program = run::compile(tools, &name, &source, &arguments, &library);
        let mut caller = program.caller();
        for [a, b, n] in [[1, 2, 9], [2, 1, 9], [u32::MAX, 0, 1]] {
            let one = |i| if a < b { 7 } else { i };
            let expected = (0..n).fold(0_u32, |sum, i| sum.wrapping_add(one(i)));
            let found = run::call(&program, &mut caller, "compare", &[a, b, n]);
            assert_eq!(found[0], expected, "{level}: {a} {b} {n}");
        }
    }
    println!("registers that nobody reads are marked, and additions leave a loop");
}

/// The ISA whose hand-written rules have the loads for [`check_operators`].
const WITH_OPERATORS: &str = "lanai";

/// A load whose operator decides whether it reads the carry flag. An earlier instruction
/// that sets the flag must stay if the load adds it, and can go if not.
pub fn check_operators(isa: &str, model: &TargetModel, tools: &Tools) {
    if isa != WITH_OPERATORS || only_required() {
        println!("only {WITH_OPERATORS} has rules for this");
        return;
    }
    let ir = |offset: u32| {
        format!(
            "@words = global [4 x i32] [i32 5, i32 6, i32 7, i32 8]\n\
             define ptr @address() {{\n  ret ptr @words\n}}\n\
             define i32 @read(ptr %p, i32 %i) {{\n  \
               %q = getelementptr i8, ptr %p, i32 %i\n  \
               %r = getelementptr i8, ptr %q, i32 {offset}\n  \
               %x = load i32, ptr %r\n  ret i32 %x\n}}\n"
        )
    };
    let library = run::library(tools);
    // The rule, what it adds, the setter that must stay, and whether the load needs its flag.
    let cases = [
        ("load32_sum", 0, None, false),
        ("load32_sum_after_flags", 0, None, false),
        ("load32_sum_and_1", 1, Some("I_SUBS_R"), true),
    ];
    for (rule, offset, setter, needs_flag) in cases {
        let source = ir(offset);
        let input = tools.write(&format!("{rule}.ll"), &source);
        let rule = format!("-{}-test-preferred-rule={rule}", model.names.triple);
        let options = ["-O2", "-verify-machineinstrs", &rule];
        let print = tools.print_stages();
        let stages = ["-o", "-", &print[0], &print[1], &print[2]];
        let printed = tools.llc(&[&options[..], &stages].concat(), &input);
        printed.succeeded();
        let problems = wrong_marks(model.abi, &printed.errors);
        assert!(problems.is_empty(), "{rule}: {}", problems.join("\n"));

        // After the last stage, the compiler does not change the instructions any more.
        let (_, last) = printed.errors.rsplit_once("function read").unwrap();
        let lines = |opcode: &str| -> Vec<&str> {
            let lines = last.lines();
            lines.filter(|line| line.contains(opcode)).collect()
        };
        let [load] = lines("I_LD_RRM ")[..] else {
            panic!("{rule}: one load is expected:\n{last}");
        };
        assert_eq!(
            !load.contains("undef $r_sr_c"),
            needs_flag,
            "{rule}: {load}"
        );
        let setters: Vec<_> = ["I_SUBS_R ", "I_ADDS_R "].map(lines).concat();
        assert_eq!(
            setters.len(),
            usize::from(setter.is_some()),
            "{rule}:\n{last}"
        );
        for (found, expected) in setters.iter().zip(setter) {
            assert!(found.contains(expected), "{rule}: {found}");
            assert!(found.contains("implicit-def $r_sr_c"), "{rule}: {found}");
        }

        let name = format!("{rule}-run.ll");
        let program = run::compile(tools, &name, &source, &options, &library);
        let mut caller = program.caller();
        let address = run::call(&program, &mut caller, "address", &[])[0];
        for (index, expected) in (0..).zip([5, 6, 7, 8]) {
            let distance = (4 * index as u32).wrapping_sub(offset);
            let found = run::call(&program, &mut caller, "read", &[address, distance]);
            assert_eq!(found[0], expected, "{rule}: {index}");
        }
    }
    println!("a setter of a flag stays exactly if the operator of a load reads the flag");
}

/// The check must notice each kind of mistake.
#[test]
fn wrong_marks_are_found() {
    let abi = toy_isas::toyflags::abi();
    let flags = |marks: [&str; 4]| {
        let names = ["z", "n", "c", "v"].iter().zip(marks);
        let flags = names.map(|(name, mark)| format!("implicit-def {mark}$r_flag_{name}"));
        flags.collect::<Vec<_>>().join(", ")
    };
    let dead = "dead ";
    let count = |lines: &[String]| {
        let text = format!("bb.0:\n  {}\n", lines.join("\n  "));
        wrong_marks(&abi, &text).len()
    };
    let add = |marks| format!("$r_r1 = I_ADD_R $r_r2, $r_r3, {}", flags(marks));
    let compare = |marks| format!("I_CMP_R $r_r2, $r_r3, {}", flags(marks));
    let branch = "I_BEQ_L %bb.0, implicit killed $r_flag_z".to_string();
    assert_eq!(count(&[add([dead; 4])]), 0);
    assert_eq!(count(&[add([dead, dead, "", dead])]), 1);
    let right = compare(["", dead, dead, dead]);
    assert_eq!(count(&[right.clone(), branch.clone()]), 0);
    assert_eq!(count(&[compare([dead; 4]), branch.clone()]), 1);
    // The addition overwrites what the branch should read.
    assert_eq!(count(&[right.clone(), add([dead; 4]), branch.clone()]), 2);
    // Nothing gave the flag a value.
    assert_eq!(count(std::slice::from_ref(&branch)), 1);

    // The block after the comparison needs a flag, or only an unrelated one does.
    let across = |comparison: &String, successor, live_in| {
        let text = format!(
            "bb.0:\n  successors: %bb.{successor}(0x80000000)\n  {comparison}\n\n\
             bb.1:\n  RETURN\n\nbb.2 (align 4):\n  liveins: $r_r1, {live_in}\n  {branch}\n"
        );
        wrong_marks(&abi, &text).len()
    };
    let all_dead = compare([dead; 4]);
    assert_eq!(across(&right, 2, "$r_flag_z"), 0);
    assert_eq!(across(&right, 1, "$r_flag_z"), 1);
    assert_eq!(across(&all_dead, 2, "$r_flag_z"), 1);
    assert_eq!(across(&all_dead, 1, "$r_flag_z"), 0);
    // Without the live-in, the branch reads a flag without a value too.
    assert_eq!(across(&right, 2, "$r_r2"), 2);
    // The comparison gives a value only to the flags that it writes.
    let other = "I_CMP_R $r_r2, $r_r3, implicit-def dead $r_flag_n".to_string();
    assert_eq!(across(&other, 2, "$r_flag_z"), 1);

    // No flag keeps its value in a call.
    let call = "CALL @f, <regmask $r_r7 $r_r8>, implicit-def $r_r1".to_string();
    assert_eq!(count(&[all_dead, call.clone()]), 0);
    assert_eq!(count(&[right.clone(), call.clone()]), 1);
    assert_eq!(count(&[right.clone(), call.clone(), branch.clone()]), 2);
    // But an instruction in the call's delay slot still reads it.
    let slot = |instruction: &str| format!("{call} {{\n    {instruction}\n  }}");
    let filled = slot(&branch);
    assert_eq!(count(&[right.clone(), filled.clone()]), 0);
    assert_eq!(count(std::slice::from_ref(&filled)), 1);
    assert_eq!(count(&[right.clone(), slot("NOP")]), 1);
    // What it writes is gone after the call.
    assert_eq!(count(&[slot(&right)]), 1);
    assert_eq!(count(&[slot(&right), branch.clone()]), 2);
    // A live-in neither, and the first block cannot have one.
    let live = "liveins: $r_flag_z".to_string();
    assert_eq!(count(&[live.clone(), branch.clone()]), 1);
    assert_eq!(count(&[live, call, branch]), 2);
}
