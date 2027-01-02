//! Good rules pass and wrong ones are refused, with the reason. The random tester
//! and the prover must agree about all of them.
mod common;
#[path = "../../../tests/shown_names.rs"]
mod shown_names;

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    sync::LazyLock,
    thread,
    time::Duration,
};

use isa_abi::{
    Abi,
    registers::{Preservation, ReturnAddress},
};
use isa_spec::{
    bit::Bit,
    evaluator::State,
    isa_specification::{ArchitecturalRegister, and, field_in, fields_differ},
    machine::Machine,
    semantic_matching::{BitWord, MachineState},
    syntax::{NEGATIVE_ZERO, OperandKind},
};
use model::{Destination, TargetModel, Write};
use prover::Answer;
use rand::{SeedableRng, rngs::StdRng};
use rules::{
    Action, Operand, Place, Refusals, Rule, RuleSet,
    cases::KnownCases,
    choices,
    compiler::{Compiler, Free, Register, Stage, Tree},
    cost::{Cost, RuleCost},
    number::Number,
    operation::{Binary, Comparison, Operation},
    registers::{Assignment, Registers},
    stack_pointer::StackPointer,
    test::{About, Case, Chosen, Failure, Placement, assign, test},
    work_list::{Cycles, Entry, NoList, State as Coverage, Warning, WorkList, cycles},
};
use shown_names::shown_names;

use common::{
    LIMIT, RUNS, Target, Toy, both, check, fails, instruction, marked, passes, toyflags, toymin,
    toyshort, toyshort_with_implicit_r3,
};

/// Shared, because deriving this model takes seconds.
fn arm() -> &'static TargetModel<'static> {
    static MACHINE: LazyLock<Toy> = LazyLock::new(|| (isa_arm::machine(), isa_arm::abi::aapcs32()));
    static MODEL: LazyLock<TargetModel> =
        LazyLock::new(|| TargetModel::derive(&MACHINE.0, &MACHINE.1).unwrap());
    &MODEL
}

/// The entries of the work list for which the compiler would fail, by name.
fn errors(model: &TargetModel, text: &str) -> Vec<Entry> {
    let rules = marked(model, text);
    let list = WorkList::new(model, &rules).unwrap();
    list.errors().cloned().collect()
}

fn warnings(model: &TargetModel, text: &str) -> Vec<Warning> {
    let rules = marked(model, text);
    WorkList::new(model, &rules).unwrap().warnings
}

fn missing(model: &TargetModel, text: &str) -> Vec<String> {
    let errors = errors(model, text).into_iter();
    errors.map(|entry| entry.name).collect()
}

#[test]
fn toymin_is_complete() {
    let text = include_str!("../../../tests/unproved-rules/toymin.rules");
    passes(toymin(), text);
    let (machine, abi) = toymin();
    let model = TargetModel::derive(&machine, &abi).unwrap();
    assert_eq!(missing(&model, text), [""; 0]);

    let without = |name: &str| {
        let rules = text.split("\n\n");
        let others = rules.filter(|rule| rule.lines().next() != Some(name));
        let others: Vec<_> = others.collect();
        assert!(others.join("\n\n").len() < text.len(), "{name}");
        errors(&model, &others.join("\n\n"))
    };
    let names = |name: &str| -> Vec<_> {
        let errors = without(name).into_iter();
        errors.map(|entry| entry.name).collect()
    };
    // `select_by_parts` writes a select with subtractions, but a branch can do it too.
    assert_eq!(names("select sub"), ["`sub`"]);
    // The rewrites of `sext8` and `sext16` need shifts by constants, which
    // the general shift also covers.
    assert_eq!(names("select shl_constant"), [""; 0]);
    assert_eq!(names("rewrite sext8"), ["`sext8`", "`load8s`"]);
    assert_eq!(
        names("select symbol"),
        ["the address of a symbol", "the address of a far jump"]
    );
    // Rules that make constants for other operations need it too.
    let constant = &without("select constant")[0];
    assert_eq!(constant.name, "a constant");
    let problem = constant.problem.as_ref().unwrap();
    assert!(problem.contains("#c = 0x"), "{problem}");
    // `ges` is the opposite, and `gts` the opposite with swapped operands.
    assert_eq!(names("select branch_lts"), [""; 0]);
}

#[test]
fn tied_operands_pools_and_the_stack_pointer() {
    passes(
        toyshort(),
        "
        select add
          (add $a $b)
          ADD rd=$a -> $dst rs=$b

        select three
          (sub (sub $a $b) $c)
          SUB rd=$a -> $t rs=$b
          SUB rd=$t -> $dst rs=$c

        select constant
          (value #c)
          LDPC rd=$dst target=pool(c)

        select symbol
          (value @s)
          LDPC rd=$dst target=pool(@s)

        select adjust
          (add sp #c) -> sp
          ADDSP imm=c

        select frame_load
          (load32 (add sp #c))
          LDSP rd=$dst imm=c
        ",
    );
}

#[test]
fn flags_and_delay_slots() {
    passes(
        toyflags(),
        "
        select branch_eq
          (branch (eq $a $b) @l)
          CMP ra=$a rb=$b
          BEQ target=@l
        ",
    );
    fails(
        toyflags(),
        "
        select branch_eq
          (branch (eq $a $b) @l)
          CMP ra=$a rb=$b
          BNE target=@l
        ",
        "instead of",
    );
    fails(
        toyflags(),
        "
        select branch_eq
          (branch (eq $a $b) @l)
          BEQ target=@l
        ",
        "it reads `flag_z` by itself: `flag_z` has no known value",
    );
}

#[test]
fn wrong_calculations() {
    let toymin_rules = [
        ("(add $a $b)", "SUB rd=$dst ra=$a rb=$b"),
        ("(sub $a $b)", "SUB rd=$dst ra=$b rb=$a"),
        ("(ltu $a $b)", "SLT rd=$dst ra=$a rb=$b"),
        ("(shru $a #c)", "SRAI rd=$dst ra=$a shamt=c"),
        // `ori` zero-extends.
        (
            "(value #c)\n if c >= -0x8000 && c < 0x8000",
            "LUI rd=$z imm=0\n ORI rd=$dst ra=$z imm=zext(c, 16)",
        ),
        // `lui` leaves the low half 0.
        ("(value #c)", "LUI rd=$dst imm=zext(c >> 16, 16)"),
        (
            "(value @s)",
            "LUI rd=$h imm=reloc(\"%hi\", @s)\n ADDI rd=$dst ra=$h imm=reloc(\"%lo\", @s)",
        ),
        ("(load8u $a)", "LHU rd=$dst imm=0 ra=$a"),
        ("(load16u $a)", "LHU rd=$dst imm=2 ra=$a"),
        ("(store16 $a $v)", "SB rs=$v imm=0 ra=$a"),
        ("(store8 $a $v)", "SH rs=$v imm=0 ra=$a"),
        ("(store32 $a $v)", "SW rs=$a imm=0 ra=$v"),
        ("(branch (ltu $a $b) @l)", "BLT ra=$a rb=$b target=@l"),
        ("(branch (ltu $a $b) @l)", "BGEU ra=$a rb=$b target=@l"),
    ];
    for (pattern, steps) in toymin_rules {
        let rule = format!("select wrong\n {pattern}\n {steps}\n");
        let error = check(toymin(), &rule).expect_err(&rule);
        assert!(!error.contains("applied to none"), "{rule}{error}");
    }
    fails(
        toymin(),
        "rewrite wrong\n (sext8 $a)\n (shru (shl $a 24) 24)",
        "instead of",
    );
}

/// Likely mistakes for LLVM's special integer operations: the other signedness,
/// the other direction, or a case that is easy to forget.
#[test]
fn wrong_special_operations() {
    let rewrites = [
        ("(rotl $a $b)", "(rotr $a $b)"),
        ("(rotr $a $b)", "(rotl $a $b)"),
        ("(fshl $a $b $c)", "(fshr $a $b $c)"),
        ("(fshr $a $b $c)", "(fshr $b $a $c)"),
        ("(mins $a $b)", "(minu $a $b)"),
        ("(maxs $a $b)", "(maxu $a $b)"),
        ("(minu $a $b)", "(mins $a $b)"),
        ("(maxu $a $b)", "(maxs $a $b)"),
        ("(abs $a)", "(maxs $a 0)"),
        // The difference can overflow.
        ("(abds $a $b)", "(abs (sub $a $b))"),
        ("(abdu $a $b)", "(abs (sub $a $b))"),
        ("(avgflooru $a $b)", "(shru (add $a $b) 1)"),
        ("(avgceilu $a $b)", "(avgflooru $a $b)"),
        ("(avgfloors $a $b)", "(shrs (add $a $b) 1)"),
        ("(avgceils $a $b)", "(avgceilu $a $b)"),
        ("(addsatu $a $b)", "(add $a $b)"),
        ("(addsats $a $b)", "(add $a $b)"),
        ("(subsatu $a $b)", "(sub $a $b)"),
        ("(subsats $a $b)", "(sub $a $b)"),
        ("(shlsatu $a $b)", "(shl $a $b)"),
        ("(shlsats $a $b)", "(shlsatu $a $b)"),
        ("(ctlz $a)", "(cttz $a)"),
        // Only the results for 0 differ.
        ("(ctlz $a)", "(ctls (shru $a 1))"),
        ("(cttz $a)", "(sub 31 (ctlz (and $a (sub 0 $a))))"),
        ("(ctlznz $a)", "(cttz $a)"),
        ("(cttznz $a)", "(ctlz $a)"),
        ("(ctls $a)", "(ctlz $a)"),
        ("(ctpop $a)", "(sub 32 (ctlz $a))"),
        ("(bswap $a)", "(bitreverse $a)"),
        ("(bitreverse $a)", "(bswap $a)"),
        ("(cmps $a $b)", "(cmpu $a $b)"),
        ("(cmpu $a $b)", "(sub $a $b)"),
        ("(clmul $a $b)", "(mul $a $b)"),
        ("(bfxu $a $b $c)", "(shru $a $b)"),
        ("(bfxs $a 4 8)", "(bfxu $a 4 8)"),
    ];
    for (pattern, replacement) in rewrites {
        let rule = format!("rewrite wrong\n {pattern}\n {replacement}\n");
        fails(toymin(), &rule, "instead of");
    }
}

/// `$t` and `$b` cannot share a register: `$b` is read after `$t` is written.
/// The tester must know which values can, and must try it.
#[test]
fn registers_are_shared_only_when_free() {
    passes(
        toymin(),
        "
        select late_use
          (add (add $a $b) $b)
          ADD rd=$t ra=$a rb=$b
          ADD rd=$dst ra=$t rb=$b

        select unused_value_after_the_result
          (add $a $b)
          ADD rd=$dst ra=$a rb=$b
          SUB rd=$t ra=$a rb=$b
        ",
    );
    passes(
        toyshort(),
        "
        select reversed
          (sub $a $b)
          MOV rd=$t rs=$a
          SUB rd=$t -> $dst rs=$b
        ",
    );
}

/// Expressions of any depth must not fill the stack of the program.
#[test]
fn deep_expressions_are_refused() {
    let check = |pattern: &str, condition: &str| {
        let text = format!("rewrite deep\n {pattern}\n if {condition}\n $a");
        check(toymin(), &text)
    };
    let nested = |n: usize| format!("{}$a{}", "(xor ".repeat(n), " $b)".repeat(n));
    let conditions = [
        |n: usize| format!("{}1{}", "(".repeat(n), ")".repeat(n)),
        |n: usize| format!("{}1", "-".repeat(n)),
        |n: usize| format!("1{}", " + 1".repeat(n)),
        |n: usize| format!("{}1{}", "sext(".repeat(n), ", 8)".repeat(n)),
    ];
    let is_too_long = |result: Result<(), String>| {
        result.is_err_and(|error| error.contains("at most 500 are allowed"))
    };
    assert!(is_too_long(check(&nested(200_000), "1")));
    // The deepest ones that are allowed. A pattern has another limit.
    let text = format!("rewrite deep\n (xor $a $b)\n {}", nested(124));
    fails(toymin(), &text, "for ");
    for (condition, most) in conditions.iter().zip([249, 498, 249, 99]) {
        assert!(is_too_long(check("(xor $a $b)", &condition(200_000))));
        assert!(!is_too_long(check("(xor $a $b)", &condition(most))));
    }
}

/// The work for a rule grows with both, before its proof has a time limit.
#[test]
fn a_rule_has_few_instructions_and_a_short_name() {
    let rule = |name: usize, steps: usize| {
        let step = "\n MOV rd=$dst rs=$a";
        format!(
            "select {}\n (copy $a){}",
            "n".repeat(name),
            step.repeat(steps)
        )
    };
    let read = |text: &str| toyshort().with(|model| RuleSet::parse(model, text).err());
    let read = |text: &str| read(text).map(String::from);
    let check = |name, steps| read(&rule(name, steps));
    let has = |error: Option<String>, part: &str| {
        let error = error.expect("it is refused");
        assert!(error.contains(part), "{error}");
    };
    // The largest ones are refused only because `$dst` is written again.
    has(check(100, 50), "$dst");
    // A condition, comments and empty lines are no instructions.
    let with_others = rule(100, 50).replacen("\n MOV", "\n if 1\n\n ; first\n MOV", 1);
    has(read(&with_others), "$dst");
    has(
        check(1, 51),
        "line 1: n: the rule has 51 instructions, and at most 50 are allowed. Find a shorter",
    );
    assert_eq!(check(100, 1), None);
    has(
        check(101, 1),
        "line 1: the name of the rule has 101 characters, and at most 100 are allowed. Choose",
    );
    // The second rule has the mistake.
    let second = format!("{}\n\n{}", rule(1, 1), rule(2, 51));
    has(read(&second), "line 5: nn: the rule has 51");
    let second = format!("{}\n\n{}", rule(1, 1), rule(101, 1));
    has(
        read(&second),
        "line 5: the name of the rule has 101 characters",
    );
}

/// Also in a comment, because a person who reads the file must see what is proved.
#[test]
fn hidden_characters_are_refused() {
    let with = |text: &str| {
        let text = format!("; ä → 1\r\nselect move\r\n\t(copy $a) ;{text}\n  MOV rd=$dst ra=$a\n");
        check(toymin(), &text)
    };
    assert_eq!(with(" é, 中 and \t tab"), Ok(()));
    assert_eq!(with("\r"), Ok(()), "it is the end of the line");
    for (hidden, code) in [
        ("\rselect evil", "U+000D"),
        ("\0", "U+0000"),
        ("\u{1b}[2J", "U+001B"),
        ("\u{b}", "U+000B"),
        ("\u{85}", "U+0085"),
        ("\u{a0}", "U+00A0"),
        ("\u{ad}", "U+00AD"),
        ("\u{200b}", "U+200B"),
        ("\u{2028}", "U+2028"),
        ("\u{202e}", "U+202E"),
        ("\u{2066}", "U+2066"),
        ("\u{feff}", "U+FEFF"),
        ("\u{e0041}", "U+E0041"),
    ] {
        let error = with(hidden).unwrap_err();
        assert!(
            error.starts_with(&format!("line 3: the character {code} ")),
            "{error}"
        );
    }
}

#[test]
fn refused_before_any_test() {
    let cases = [
        (
            "(add $a $b)",
            "ADD rd=$dst ra=$a rb=$c",
            "`$c` has no value yet",
        ),
        (
            "(add $a $b)",
            "ADD rd=$t ra=$a rb=$b",
            "no instruction writes the result",
        ),
        (
            "(add $a $b)",
            "ADD rd=$a ra=$a rb=$b",
            "`$a` has a value already",
        ),
        ("(add $a $b)", "ADD rd=r14 ra=$a rb=$b", "it writes `r14`"),
        (
            "(add sp #c) -> r14",
            "ADDI rd=$dst ra=r14 imm=c",
            "no instruction writes the result",
        ),
        (
            "(add $a $b)",
            "ADD rd=$dst ra=$a rb=r5",
            "`r5` has no known value",
        ),
        (
            "(add $a $b)",
            "ADD rd=$a -> $dst ra=$a rb=$b",
            "it only writes a register",
        ),
        (
            "(add $a $b)",
            "CALL target=0\n ADD rd=$dst ra=$a rb=$b",
            "it changes the PC",
        ),
        ("(add $a #c)", "ADDI rd=$dst ra=$a imm=d", "no constant `d`"),
        (
            "(value @s)",
            "SLLI rd=$dst ra=r14 shamt=@s",
            "has no relocation for a plain symbol",
        ),
        (
            "(value @s)",
            "LUI rd=$dst imm=reloc(\"%hi\", @t)",
            "the pattern has no symbol `t`",
        ),
        (
            "(value #c)",
            "LW rd=$dst imm=pool(c) ra=sp",
            "is not the distance from the PC",
        ),
        (
            "(store32 $a $v)",
            "LW rd=$dst imm=0 ra=$a",
            "has no value to store",
        ),
        (
            "(branch (eq $a $b) @l)",
            "ADD rd=$t ra=$a rb=$b",
            "must end with a jump",
        ),
        (
            "(branch $a @l)",
            "BEQ ra=$a rb=$a target=@l",
            "must be a comparison",
        ),
        (
            "(add (store8 $a $b) $c)",
            "MOV rd=$dst ra=$a",
            "`store8` has no value",
        ),
        ("$a", "MOV rd=$dst ra=$a", "a pattern must be an operation"),
        (
            "(add $dst $b)",
            "ADD rd=$t ra=$dst rb=$b",
            "is the result, not an operand",
        ),
    ];
    for (pattern, steps, reason) in cases {
        fails(
            toymin(),
            &format!("select wrong\n {pattern}\n {steps}\n"),
            reason,
        );
    }
}

/// An agent that writes `#32` means the number, so the refusal says how to write it (Q415).
#[test]
fn a_number_is_no_constant_of_the_pattern() {
    let rule = |zero: &str| format!("rewrite rotate\n (rotl $a $b)\n (rotr $a (sub {zero} $b))\n");
    for zero in ["#0", "(value #0)"] {
        let advice = "no constant `0`. Write the number itself without `#`, as in `(add $a 0)`.";
        fails(toymin(), &rule(zero), advice);
    }
    passes(toymin(), &rule("0"));
    passes(toymin(), &rule("(value 0)"));
}

/// The compiler has a bit for each node of a pattern.
#[test]
fn patterns_have_a_limited_size() {
    // `xor` has two operands, so this has an odd number of nodes.
    let pattern = |xors: usize| format!("{}$a{}", "(xor ".repeat(xors), " $b)".repeat(xors));
    let steps = |xors: usize, abs: bool| {
        let from = |index: usize| match index {
            0 => "$a".to_owned(),
            _ => format!("$t{index}"),
        };
        let step = |index| format!(" XOR rd=$t{} ra={} rb=$b\n", index + 1, from(index));
        let all: String = (0..xors).map(step).collect();
        // 1 if the number is negative, for the lowest bit of the absolute value.
        let last = from(xors);
        match abs {
            false => format!("{all} MOV rd=$dst ra={last}"),
            true => format!(
                "{all} SRAI rd=$s ra={last} shamt=31\n XOR rd=$x ra={last} rb=$s\n SUB rd=$dst ra=$x rb=$s"
            ),
        }
    };
    let select = |pattern: &str, steps: &str| format!("select large\n {pattern}\n{steps}");
    let largest = format!("(abs {})", pattern(15));
    passes(toymin(), &select(&largest, &steps(15, true)));
    let reason = "the pattern has 33 parts, and at most 32 are allowed";
    fails(toymin(), &select(&pattern(16), &steps(16, false)), reason);
    let rewrite = |pattern: &str| format!("rewrite large\n {pattern}\n (copy $a)");
    fails(toymin(), &rewrite(&pattern(16)), reason);
    fails(toymin(), &rewrite(&pattern(17)), "the pattern has 35 parts");
}

/// Branches become instructions only after the words near the code have got their
/// places.
#[test]
fn branches_have_no_words_near_the_code() {
    for (pattern, word) in [
        ("(eq $a #c)", "c"),
        ("(eq $a (value @s))", "@s"),
        ("(eq $a 5)", "5"),
    ] {
        let rule = |load: &str, branch: &str| {
            format!(
                "select wrong\n (branch {pattern} @l)\n {load}=pool({word})\n {branch} target=@l"
            )
        };
        let reason = "cannot be `pool(...)` in a rule for `branch`";
        let short = rule("LDPC rd=$t target", "CMP rs=$a rb=$t\n BEQ");
        fails(
            toyshort(),
            &short,
            &format!("`LDPC`: operand `target` {reason}"),
        );
        let arm_rule = rule("LDR_I_PCREL rd=$t offset", "CMP_R rn=$a rm=$t\n BEQ");
        fails(
            arm(),
            &arm_rule,
            &format!("`LDR_I_PCREL`: operand `offset` {reason}"),
        );
    }
    // What the error says to do instead.
    passes(
        toyshort(),
        "
        select branch
          (branch (eq $a $b) @l)
          CMP rs=$a rb=$b
          BEQ target=@l

        select constant
          (value #c)
          LDPC rd=$dst target=pool(c)
        ",
    );
}

/// Other code can change a register between the operations of a replacement, unless
/// the pattern reads it, or nothing ever changes it. The same holds between the
/// instructions of a rule.
#[test]
fn fixed_registers_must_keep_their_value() {
    let fails_with = |target: &dyn Fn() -> Toy, replacement: &str, reason: &str| {
        let rule = format!("rewrite wrong\n (copy $a)\n {replacement}");
        fails(target(), &rule, reason);
    };
    let unknown = "`r5` has no known value";
    fails_with(&toyshort, "(sub (add r5 $a) r5)", unknown);
    fails_with(&toymin, "(sub (add $a (xor r5 1)) (xor r5 1))", unknown);
    fails(
        toymin(),
        "select wrong\n (copy $a)\n XOR rd=$t ra=$a rb=r5\n XOR rd=$dst ra=$t rb=r5",
        unknown,
    );
    // Not even if the pattern reads the PC: it is different for each instruction.
    let changes = "has another value at each instruction";
    for rule in [
        "rewrite wrong\n (copy $a)\n (sub (add pc $a) pc)",
        "rewrite wrong\n (add pc $a)\n (sub pc (sub 0 $a))",
        "select wrong\n (add pc $a)\n ADD_R rd=$dst rn=pc rm=$a",
        "select wrong\n (copy $a)\n ADD_R rd=$t rn=pc rm=$a\n SUB_R rd=$dst rn=$t rm=pc",
    ] {
        fails(arm(), rule, changes);
    }

    // The stack pointer, a register of the pattern, and one that never changes.
    let sum = "(sub (add {} $a) {})";
    passes(
        toymin(),
        &format!("rewrite sp\n (copy $a)\n {}", sum.replace("{}", "sp")),
    );
    let r5 = "rewrite pattern\n (add r5 $a)\n (sub $a (sub 0 r5))";
    passes(toymin(), r5);
    let riscv = || (isa_riscv::machine(), isa_riscv::abi::ilp32());
    let zero = format!("rewrite zero\n (copy $a)\n {}", sum.replace("{}", "zero"));
    passes(riscv(), &zero);
}

#[test]
fn mistakes_in_the_text_name_their_line() {
    let good = "select a\n (add $a $b)\n ADD rd=$dst ra=$a rb=$b\n";
    let cases = [
        (format!("{good}\n{good}"), "line 5: two rules are named a"),
        ("select a\n (plus $a $b)\n".into(), "line 2"),
        ("select a\n (add $a)\n".into(), "line 2"),
        ("select a\n (add $a $b)\n PLUS rd=$dst\n".into(), "line 3"),
        (
            "select a\n (add $a $b)\n ADD rd=$dst ra=$a\n".into(),
            "line 3",
        ),
        (
            "select a\n (add $a $b)\n".into(),
            "line 1: a: no instructions",
        ),
        (
            "rewrite a\n (add $a $b)\n (sub $a $b)\n (sub $a $b)".into(),
            "line 1",
        ),
    ];
    for (text, line) in cases {
        fails(toymin(), &text, line);
    }
}

#[test]
fn a_rewrite_keeps_the_kind_of_operation() {
    let text = "rewrite wrong\n (store8 $a $b)\n (add $a $b)";
    fails(toymin(), text, "only one side has a value");
}

/// The specification still calculates something there, which may not be what the
/// hardware does.
#[test]
fn cases_that_the_manual_does_not_define() {
    let or1k = || (isa_or1k::machine(), isa_or1k::abi::abi());
    let lanai = || (isa_lanai::machine(), isa_lanai::abi::abi());
    // The pattern is undefined in the same cases. For `shl` that is only its
    // result, so the rule must be refused. The prover (unit 4) makes this stricter.
    check(
        or1k(),
        "select divs\n (divs $a $b)\n DIV rd=$dst ra=$a rb=$b",
    )
    .unwrap();
    // Here only the pattern's result is undefined, but the instruction could do
    // anything. It must not, because it can run although nobody uses the result.
    fails(
        lanai(),
        "select wrong\n (shl $a $b)\n SH_R rs1=$a rs2=$b rd=$dst",
        "if the shift amount in Rs2 is not from -31 to 31",
    );
    passes(
        lanai(),
        "select shl\n (shl $a $b)\n SLI imm=31 rd=$m\n AND_R rs1=$b rs2=$m rd=$t\n \
         SH_R rs1=$a rs2=$t rd=$dst",
    );
    // Although nothing uses the result.
    fails(
        or1k(),
        "select wrong\n (copy $a)\n DIVU rd=$t ra=$a rb=$a\n ORI rd=$dst ra=$a imm=0",
        "the manual does not define `DIVU` for $a = 0x0,",
    );
    fails(
        or1k(),
        "select wrong\n (copy $a)\n DIVU rd=$t ra=$a rb=$a\n ORI rd=$dst ra=$a imm=0",
        "if the divisor in rB is 0",
    );
    // Only one of the two cases is undefined in the pattern.
    fails(
        or1k(),
        "select wrong\n (divu $a $b)\n DIV rd=$t ra=$a rb=$b\n DIVU rd=$dst ra=$a rb=$b",
        "if it divides the smallest number by -1",
    );
    // The specification uses the lowest bits, as `shl` does.
    fails(
        lanai(),
        "select wrong\n (shl $a (and $b 31))\n SH_R rs1=$a rs2=$b rd=$dst",
        "if the shift amount in Rs2 is not from -31 to 31",
    );
}

#[test]
fn coverage_needs_general_rules_that_end() {
    let (machine, abi) = toymin();
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let text = "
        select add
          (add $a #c)
          ADDI rd=$dst ra=$a imm=c

        rewrite xor
          (xor $a $b)
          (xor $b $a)

        select branch_eq
          (branch (eq $a 0) @l)
          BEQ ra=$a rb=$a target=@l
        ";
    let missing = missing(&model, text);
    for name in ["`add`", "`xor`", "a branch on `eq`"] {
        assert!(missing.contains(&name.into()), "{name}: {missing:?}");
    }
}

/// An operation that LLVM replaces needs no rule. A rule for any operands makes it
/// legal, and then a rewrite needs rules for its replacement: the legalizer has
/// already run. A rule only for some operands leaves the operation to LLVM.
#[test]
fn rewrites_of_optional_operations_need_rules() {
    let (machine, abi) = toymin();
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let basic = include_str!("../../../tests/unproved-rules/toymin.rules");
    let missing = |rule: &str| missing(&model, &format!("{basic}\n{rule}\n"));
    let general = "rewrite rotr\n (rotr $a $b)\n \
        (or (shru $a (and $b 31)) (shl $a (and (sub 0 $b) 31)))\n";
    let constant = "rewrite rotr_constant\n (rotr $a #c)\n \
        (or (shru $a #(c & 31)) (shl $a #(-c & 31)))\n";
    let rotl = "rewrite rotl\n (rotl $a $b)\n (rotr $a (sub 0 $b))\n";
    passes(toymin(), &[general, constant, rotl].join("\n"));
    assert_eq!(missing(""), [""; 0]);
    assert_eq!(missing(general), [""; 0]);
    assert_eq!(missing(constant), [""; 0]);
    assert_eq!(missing(rotl), ["`rotl`"]);
    assert_eq!(missing(&[general, rotl].join("\n")), [""; 0]);

    // A replacement with a number needs a rule only for this number.
    let swap = "rewrite bswap\n (bswap $a)\n (or \
        (and (rotr $a 8) 0xff00ff00) (and (rotr $a 24) 0xff00ff))\n";
    passes(toymin(), &[swap, constant].join("\n"));
    assert_eq!(missing(swap), ["`bswap`"]);
    assert_eq!(missing(&[constant, swap].join("\n")), [""; 0]);
    // The result of `rotr_8` has no way, but the other rule does.
    let rotr_8 = "rewrite rotr_8\n (rotr $a 8)\n (rotl $a 24)\n";
    let both = [constant, rotr_8, swap].join("\n");
    assert_eq!(missing(&both), [""; 0]);
    let refused = [
        // Another number, and one of the two.
        constant.replace("(rotr $a #c)\n", "(rotr $a #c)\n if c == 9\n"),
        constant.replace("(rotr $a #c)\n", "(rotr $a #c)\n if c == 8\n"),
        // A replacement that needs a rule itself.
        "rewrite rotr\n (rotr $a #c)\n (rotl $a #(-c & 31))\n".into(),
        // Two rewrites into each other.
        "rewrite rotr\n (rotr $a #c)\n (rotl $a #(-c & 31))\n\n\
         rewrite rotl\n (rotl $a #c)\n (rotr $a #(-c & 31))\n"
            .into(),
    ];
    for rule in refused {
        assert_eq!(missing(&format!("{rule}\n{swap}")), ["`bswap`"], "{rule}");
    }
    // The compiler calculates with signed constants, and does not use a rule for
    // a fixed register for another result.
    let last = "rewrite bswap\n (bswap $a)\n (rotr $a 0xffffffff)\n";
    let below = |sign: &str| constant.replace("#c)\n", &format!("#c)\n if c {sign} 0\n"));
    assert_eq!(missing(&format!("{}\n{last}", below("<"))), [""; 0]);
    assert_eq!(missing(&format!("{}\n{last}", below(">"))), ["`bswap`"]);
    let select = |into: &str, result: &str| {
        let rule = format!("select rotr\n (rotr $a #c){into}\n ADDI rd={result} ra=$a imm=0\n");
        missing(&format!("{rule}\n{last}"))
    };
    assert_eq!(select("", "$dst"), [""; 0]);
    assert_eq!(select(" -> sp", "sp"), ["`bswap`"]);

    // A rewrite that does not work is no error if a rule for any operands is there (Q410).
    let found = missing(&[general, rotr_8, swap].join("\n"));
    assert_eq!(found, [""; 0]);
    let rotl_a = "rewrite rotl_a\n (rotl $a $b)\n (fshl $a $a $b)\n";
    let rotl_b = "rewrite rotl_b\n (rotl $a $b)\n \
        (or (shl $a (and $b 31)) (shru $a (and (sub 0 $b) 31)))\n";
    assert_eq!(missing(rotl_b), [""; 0]);
    assert_eq!(missing(&[rotl_a, rotl_b].join("\n")), [""; 0]);
    assert_eq!(missing(rotl_a), ["`rotl`"]);
    let add = "rewrite add_big\n (add $a #c)\n if c > 100000\n (sub (rotl $a 0) #(-c))\n";
    assert_eq!(missing(add), [""; 0]);
    // These lead back only if the operand is 7. That does not count, and the other rule has a
    // way there too. The list does not look at what they calculate.
    let mins = "rewrite mins\n (mins $a $b)\n (add $a $b)\n\n\
                rewrite mins_7\n (mins $a #c)\n if c == 7\n (mins #c $a)\n";
    let abs = "rewrite abs\n (abs $a)\n (mins $a 1)\n";
    assert_eq!(missing(&[mins, abs].join("\n")), [""; 0]);
    // A calculation that fails stops the compiler. The random tester can miss it.
    let shift = |limit: &str| {
        format!(
            "rewrite rotl_c\n (rotl $a #c)\n if {limit}\n (shl $a #((1 << c) & 31))\n\n{rotl_b}"
        )
    };
    assert_eq!(missing(&shift("c >= 0 && c < 64")), [""; 0]);
    let wrong = errors(
        &model,
        &format!("{basic}\n{}\n", shift("c >= 0 && c <= 64")),
    );
    let [rotl] = &wrong[..] else {
        panic!("{wrong:?}");
    };
    assert_eq!(rotl.name, "`rotl`");
    let problem = rotl.problem.as_deref().unwrap();
    assert!(problem.contains("shifts a number by"), "{problem}");
    // This ends, but only after more rewrites than the list and the compiler follow. That
    // changes nothing, because each constant can also be in a register.
    let rotl_c = "rewrite rotl_c\n (rotl $a #c)\n if c > 0\n (rotl $a #(c - 1))\n";
    assert_eq!(missing(&[rotl_b, rotl_c].join("\n")), [""; 0]);

    // Without another way, a required entry is open then, and an optional one is undecided.
    // Both show where the list gave up.
    let without = |name: &str| {
        let others = basic
            .split("\n\n")
            .filter(|rule| rule.lines().next() != Some(name));
        others.collect::<Vec<_>>().join("\n\n")
    };
    let and = "rewrite and_again\n (and $a $b)\n (and (xor $a 1) $b)\n";
    let open = errors(&model, &format!("{}\n{and}", without("select and")));
    let and = open.iter().find(|entry| entry.name == "`and`").unwrap();
    assert_eq!(and.state, Coverage::Open);
    let gave_up = "gave up at this chain of rewrites:";
    let problem = and.problem.as_deref().unwrap();
    assert!(problem.starts_with("not decided"), "{problem}");
    let end = format!("he tool {gave_up} `and_again` 21 times");
    assert!(problem.ends_with(&end), "{problem}");

    let all = format!("{basic}\nrewrite rotl_again\n (rotl $a $b)\n (rotl (xor $a 1) $b)\n");
    let chain = format!("the tool {gave_up} `rotl_again` 21 times");
    let warnings = warnings(&model, &all);
    let is_undecided = |w: &Warning| w.rule == "rotl_again" && w.text.contains(&chain);
    assert!(warnings.iter().any(is_undecided), "{warnings:?}");
    let list = WorkList::new(&model, &marked(&model, &all)).unwrap();
    let rotl = list.entries.iter().find(|entry| entry.name == "`rotl`");
    let rotl = rotl.unwrap();
    assert_eq!(rotl.state, Coverage::Undecided);
    let problem = rotl.problem.as_deref().unwrap();
    assert!(
        problem.starts_with("not decided") && problem.contains("`rotl_again` 21 times"),
        "{problem}"
    );
    let text = list.to_string();
    let covered = text.lines().find(|line| line.starts_with("Covered: "));
    assert!(!covered.unwrap().contains("`rotl`"), "{text}");
    assert!(text.contains(&format!("  `rotl`: {problem}.")), "{text}");
    // Something that surely fails is said first: only some constants have an undecided way.
    let add = "select add\n (add $a #c)\n if c == -16\n ADDI rd=$dst ra=$a imm=c\n";
    let more = "rewrite more\n (value #c)\n if (c & 15) == 7\n (add #(c + 16) -16)\n";
    let open = errors(&model, &format!("{add}\n{more}"));
    let constant = open
        .iter()
        .find(|entry| entry.name == "a constant")
        .unwrap();
    let problem = constant.problem.as_deref().unwrap();
    assert!(problem.contains("no rule applies for #c = "), "{problem}");
    // With the other constants, only the undecided ones are left.
    let others = "select constant\n (value #c)\n if (c & 15) != 7\n LUI rd=$dst imm=0\n";
    let open = errors(&model, &format!("{add}\n{more}\n{others}"));
    let constant = open
        .iter()
        .find(|entry| entry.name == "a constant")
        .unwrap();
    let problem = constant.problem.as_deref().unwrap();
    assert!(problem.contains("`more` 21 times"), "{problem}");
}

/// Only what surely leads back, where no other rule helps. Nothing covers any entry.
#[test]
fn finds_rewrites_that_lead_back_to_themselves() {
    let (machine, abi) = toymin();
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let found = |text: &str| -> Vec<(String, Option<String>)> {
        let cycles = cycles(
            &KnownCases::new(&model),
            &RuleSet::parse(&model, text).unwrap(),
        )
        .unwrap();
        assert_eq!(cycles.undecided, [], "{text}");
        let cycles = cycles.found.into_iter();
        cycles.map(|c| (c.rules.join(" "), c.values)).collect()
    };
    let rule = |name: &str, pattern: &str, replacement: &str| {
        format!("rewrite {name}\n {pattern}\n {replacement}\n")
    };
    let names =
        |text: &str| -> Vec<_> { found(text).into_iter().map(|(names, _)| names).collect() };

    let rotr = rule("b", "(rotr $a #c)", "(rotl $a #(-c & 31))");
    for (text, expected) in [
        // One rule, also with other constants on the way, and with swapped operands.
        (rule("a", "(rotl $a #c)", "(rotl $a #c)"), "a"),
        (rule("a", "(rotl $a #c)", "(rotl $a #(c ^ 32))"), "a"),
        (rule("a", "(rotl $a #c)", "(rotl $a #(c & 31))"), "a"),
        (rule("a", "(mul $a $b)", "(mul $b $a)"), "a"),
        (rule("a", "(add $a 0)", "(add $a 0)"), "a"),
        // Only a part of the replacement leads back.
        (
            rule("a", "(rotl $a $b)", "(or (rotl $a $b) 0)")
                + "select or\n (or $a $b)\n OR rd=$dst ra=$a rb=$b\n",
            "a",
        ),
        // Two rules, of which each one alone ends.
        (
            rule("a", "(rotl $a #c)", "(rotr $a #(-c & 31))") + &*rotr,
            "a b",
        ),
        // Only for one operand.
        (rule("a", "(mins $a #c)\n if c == 7", "(mins #c $a)"), "a"),
        // For another constant than 7, something else fails first.
        (
            rule("a", "(rotl $a #c)", "(or (rotr $a #c) (rotl $a #c))")
                + &*rule("b", "(rotr $a #c)", "(mul $a #c)")
                + "select or\n (or $a $b)\n OR rd=$dst ra=$a rb=$b\n"
                + "select mul\n (mul $a #c)\n if c == 7\n ADD rd=$dst ra=$a rb=$a\n",
            "a",
        ),
        // The value that is used twice gets a new register each time.
        (
            rule("a", "(fshl $a $b $c)", "(fshr (add $b $b) $b $b)")
                + &*rule("b", "(fshr $a $b $c)", "(fshl $a $a $b)")
                + "select add\n (add $a $b)\n ADD rd=$dst ra=$a rb=$b\n",
            "b a",
        ),
    ] {
        let names = names(&text);
        assert_eq!(names, [expected], "{text}");
    }
    let seven = found(&rule("a", "(rotl $a #c)\n if c == 7", "(rotl $a #c)"));
    assert_eq!(seven, [("a".into(), Some("for #c = 0x7".into()))]);

    for text in [
        // Each one alone.
        rotr.clone(),
        rule("a", "(rotl $a #c)", "(rotr $a #(-c & 31))"),
        // The condition ends it, after one step or many.
        rule("a", "(rotl $a #c)\n if c > 31", "(rotl $a #(c & 31))"),
        rule("a", "(rotl $a #c)\n if c > 0", "(rotl $a #(c - 1))"),
        // The second one has no constants of its own, so it looks the same each time.
        rule("a", "(rotl $a #c)\n if c > 0", "(rotr $a #(c - 1))")
            + &*rule("b", "(rotr $a $b)", "(rotl $a $b)"),
        // Another rule can write it, also with constants.
        rule("a", "(rotl $a $b)", "(rotl $a $b)")
            + "select b\n (rotl $a $b)\n ADD rd=$dst ra=$a rb=$b\n"
            + "select c\n (value #c)\n LUI rd=$dst imm=0\n",
        // Something else fails first. The list refuses such a rewrite later, with the reason.
        rule("a", "(rotl $a $b)", "(or (mul $a $b) (rotl $a $b))"),
    ] {
        assert_eq!(names(&text), [""; 0], "{text}");
    }

    // Without an answer of the solver, nobody says that there is none.
    let mut slow = TargetModel::derive(&machine, &abi).unwrap();
    slow.question_limit = Duration::ZERO;
    let text = rule("a", "(rotl $a #c)\n if c * 3 == 21", "(rotl $a #c)");
    let answer = cycles(
        &KnownCases::new(&slow),
        &RuleSet::parse(&slow, &text).unwrap(),
    );
    assert!(matches!(answer, Err(NoList::NoAnswer(_))), "{answer:?}");
}

/// Q622: each rewrite leads to both of them, each time with other operands. So there are about a
/// million ways of 20 rewrites, and none of them ends.
#[test]
fn says_which_rewrites_it_could_not_follow() {
    let (machine, abi) = toymin();
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let grow = |name: &str, number: u32| {
        format!(
            "rewrite {name}\n (sub (xor $a $b) $c)\n \
             (sub (xor (xor $a {number}) (xor $b {number})) $c)\n"
        )
    };
    let found = |text: &str| {
        let rules = RuleSet::parse(&model, text).unwrap();
        let Cycles { found, undecided } = cycles(&KnownCases::new(&model), &rules).unwrap();
        let found: Vec<_> = found.into_iter().map(|cycle| cycle.rules).collect();
        (found, undecided)
    };
    let both = grow("one", 1) + &*grow("two", 2);
    let (cycles, undecided) = found(&both);
    assert_eq!(cycles, [[""; 0]; 0]);
    let names: Vec<_> = undecided.iter().map(|warning| &*warning.rule).collect();
    assert_eq!(names, ["one", "two"]);
    for warning in &undecided {
        assert!(warning.is_about_cycles(), "{warning}");
        assert!(warning.text.starts_with("the tool gave up"), "{warning}");
    }
    // Alone, there is only one way, which ends at the limit of rewrites.
    assert_eq!(found(&grow("one", 1)), (vec![], vec![]));
    // They hide no circle of another rule.
    let same = "rewrite same\n (rotl $a #c)\n (rotl $a #c)\n";
    assert_eq!(
        found(&(both.clone() + same)),
        (vec![vec!["same".to_owned()]], undecided)
    );
    // With a way for everything, nobody has to follow them.
    let sub = "select sub\n (sub $a $b)\n SUB rd=$dst ra=$a rb=$b\n\
               select xor\n (xor $a $b)\n XOR rd=$dst ra=$a rb=$b\n\
               select constant\n (value #c)\n LUI rd=$dst imm=0\n";
    assert_eq!(found(&(both + sub)), (vec![], vec![]));
}

/// Q622: a circle counts if the same search reaches its limit only after it. One that comes too
/// late gives the warning. With `count` rules of each kind, the search for `rotl` needs
/// `2 * count * count + 2 * count + 3` steps: 2,967 for 38, and 3,123 for 39.
#[test]
fn a_circle_counts_if_it_comes_before_the_limit() {
    let (machine, abi) = toymin();
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let own = "rewrite own\n (rotl $a $b)\n (rotl $a $b)\n";
    let others = |count: u32| -> String {
        let pair = |i: u32| {
            format!(
                "rewrite a{i}\n (rotl $a $b)\n (rotr (xor $a {i}) $b)\n\
                 rewrite b{i}\n (rotr $a $b)\n (sub (xor $a {}) $b)\n",
                64 * i
            )
        };
        (1..=count).map(pair).collect()
    };
    for (text, is_found) in [
        (others(38) + own, true),
        (others(39) + own, false),
        (own.to_owned() + &*others(39), true),
    ] {
        let rules = RuleSet::parse(&model, &text).unwrap();
        let Cycles { found, undecided } = cycles(&KnownCases::new(&model), &rules).unwrap();
        let found: Vec<_> = found.into_iter().map(|cycle| cycle.rules).collect();
        let is_own = |warning: &Warning| warning.rule == "own";
        if is_found {
            assert_eq!(found, [["own"]]);
            assert_eq!(undecided, []);
        } else {
            assert_eq!(found, [[""; 0]; 0]);
            assert!(undecided.iter().any(is_own), "{undecided:?}");
        }
    }
}

/// Q622: the limit of steps is far enough away for the rules that the LLM wrote.
#[test]
fn follows_all_rewrites_of_stage_4() {
    let targets = [
        ("rv32im", (isa_riscv::machine(), isa_riscv::abi::ilp32())),
        ("lanai", (isa_lanai::machine(), isa_lanai::abi::abi())),
        ("or1k", (isa_or1k::machine(), isa_or1k::abi::abi())),
        ("arm7tdmi", (isa_arm::machine(), isa_arm::abi::aapcs32())),
    ];
    thread::scope(|scope| {
        for (isa, (machine, abi)) in &targets {
            scope.spawn(move || {
                let file = format!("../../rules/{isa}/stage4-{isa}/{isa}.rules");
                let file = Path::new(env!("CARGO_MANIFEST_DIR")).join(file);
                let text = fs::read_to_string(file).unwrap();
                let model = TargetModel::derive(machine, abi).unwrap();
                let rules = RuleSet::parse(&model, &text).unwrap();
                let is_rewrite = |rule: &Rule| matches!(rule.action, Action::Rewrite(_));
                assert!(rules.rules.iter().any(is_rewrite), "{isa}");
                let cycles = cycles(&KnownCases::new(&model), &rules).unwrap();
                assert_eq!(cycles, Cycles::default(), "{isa}");
            });
        }
    });
}

/// The error says what the question was.
#[test]
fn a_question_without_an_answer_is_an_error() {
    let (machine, abi) = toymin();
    let mut model = TargetModel::derive(&machine, &abi).unwrap();
    model.question_limit = Duration::ZERO;
    let text = include_str!("../../../tests/unproved-rules/toymin.rules");
    let list = WorkList::new(&model, &marked(&model, text));
    let error = list.err().unwrap();
    let start = "toymin: the solver has no answer, because the time for one question ran out \
         after 0 seconds. The question was for which constants the rule `constant` applies: ";
    assert!(error.starts_with(start), "{error}");
}

/// The same for constants, symbols, comparisons and branches.
#[test]
fn other_rewrites_need_rules() {
    let (machine, abi) = toymin();
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let basic = include_str!("../../../tests/unproved-rules/toymin.rules");
    // The compiler prefers a rule for the same operation that is no rewrite, so
    // this one is left out.
    let instead_of = |others: &[&str], rule: &str| {
        let all = basic.split("\n\n").chain([rule]);
        let left = all.filter(|text| !others.contains(&text.lines().next().unwrap()));
        left.collect::<Vec<_>>().join("\n\n")
    };
    let is_open = |others: &[&str], rule: &str, name: &str, problem: &str| {
        let found = errors(&model, &instead_of(others, rule));
        let is_this = |entry: &Entry| {
            let text = entry.problem.as_deref().unwrap_or_default();
            entry.name.starts_with(name) && text.contains(problem)
        };
        assert!(found.iter().any(is_this), "{rule}: {found:?}");
    };
    // A constant from two others. Only one of them has a rule for its operation.
    let halves = "rewrite halves\n (value #c)\n if (c & 0xffff) != 0\n ";
    let good = format!("{halves}(or #(c & 0xffff0000) #(c & 0xffff))\n");
    let bad = format!("{halves}(rotl #(c & 0xffff0000) #(c & 0xffff))\n");
    let constant = &["select constant"][..];
    let low = "select low\n (value #c)\n if c > 0 && c <= 0xffff\n ORI rd=$dst ra=$zero imm=c\n";
    let low = low.replace(" ORI", " LUI rd=$zero imm=0\n ORI");
    let with_low = |rule: &str| format!("{low}\n{rule}");
    assert_eq!(
        missing(&model, &instead_of(constant, &with_low(&good))),
        [""; 0]
    );
    is_open(constant, &with_low(&bad), "a constant", "#c = 0x");
    // The compiler never uses the bad one if a rule for all constants is there.
    let unused = format!("{basic}\n{bad}");
    assert_eq!(missing(&model, &unused), [""; 0]);
    let warnings = warnings(&model, &unused);
    let is_unused = |w: &Warning| w.rule == "halves" && w.text.contains("never used");
    assert!(warnings.iter().any(is_unused), "{warnings:?}");
    // Into itself, and into one that leads back.
    for replacement in ["(or #c 0)", "(xor #(c ^ 1) 1)"] {
        let rule = format!("rewrite same\n (value #c)\n if (c & 0xffff) != 0\n {replacement}\n");
        is_open(constant, &rule, "a constant", "`same` leads back to itself");
    }

    let bad = "rewrite bad_symbol\n (value @s)\n (rotl @s 0)\n";
    is_open(
        &["select symbol"],
        bad,
        "the address of a symbol",
        "no rule applies",
    );
    // Other rules can write all of these too, for example a branch for a comparison without a
    // rule. So the rewrites are not needed, and their results do not matter (Q410).
    let branch = "rewrite other_branch\n (branch (ltu $a #c) @l)\n (branch";
    for (others, rule) in [
        (
            &["select ltu"][..],
            "rewrite bad_ltu\n (ltu $a $b)\n (ltu (rotl $a 0) $b)\n",
        ),
        (
            &[],
            "rewrite bad_select\n (select (ltu $a $b) $c $d)\n \
             (select (ltu $a $b) (rotl $c 0) $d)\n",
        ),
        (&[], &format!("{branch} (ne (ltu $a #c) 0) @l)\n")),
        (&[], &format!("{branch} (ne (rotl $a #c) 0) @l)\n")),
        // The compiler can swap the operands, so this leads back.
        (&[], &format!("{branch} (gtu #c $a) @l)\n")),
    ] {
        assert_eq!(
            missing(&model, &instead_of(others, rule)),
            [""; 0],
            "{rule}"
        );
    }
}

/// A rule is hidden only if earlier ones take all of its constants. One constant decides
/// this, also if no example of the tool has it, such as 0x1234567.
#[test]
fn one_constant_decides_whether_a_rule_is_hidden() {
    let (machine, abi) = toymin();
    let model = TargetModel::derive(&machine, &abi).unwrap();
    // The same instruction for all, so that the first one in the file comes first.
    let set = |conditions: &[&str]| {
        let rules = conditions.iter().enumerate().map(|(index, condition)| {
            let condition = match *condition {
                "" => String::new(),
                condition => format!("  if {condition}\n"),
            };
            format!("select r{index}\n  (add $a #c)\n{condition}  ADDI rd=$dst ra=$a imm=0\n")
        });
        rules.collect::<Vec<_>>().join("\n")
    };
    let both = "one of the rules `r0`, `r1`";
    for (conditions, hidden) in [
        // The last one is left with one constant, and then with none.
        (&["c != 0x1234567", ""][..], &[][..]),
        (&["c != 0x1234567", "c == 0x1234567", ""], &[("r2", both)]),
        (&["c != 7", ""], &[]),
        (&["c != 7", "c == 7", ""], &[("r2", both)]),
        // The first one is the best for one constant, but the second one is enough.
        (&["c == 7", "", ""], &[("r2", "the rule `r1`")]),
        // Only one constant is its own.
        (
            &["c == 0x1234567", "c == 0x1234567"],
            &[("r1", "the rule `r0`")],
        ),
        (&["c == 0x1234566", "c == 0x1234567"], &[]),
        (&["c != 0x1234567", "c == 0x1234567"], &[]),
        (
            &["c != 0x1234566", "c == 0x1234567"],
            &[("r1", "the rule `r0`")],
        ),
        // Two together, with and without a gap of one constant.
        (&["c < 0x1234567", "c >= 0x1234567", ""], &[("r2", both)]),
        (&["c < 0x1234567", "c > 0x1234567", ""], &[]),
        (
            &["", "c == 0x1234567", "c != 7"],
            &[("r1", "the rule `r0`"), ("r2", "the rule `r0`")],
        ),
    ] {
        let warnings = warnings(&model, &set(conditions));
        let start = "it is never used: there is always a better way without it, with ";
        let found = warnings.iter().filter_map(|warning| {
            let with = warning.text.strip_prefix(start)?;
            Some((&*warning.rule, with))
        });
        assert_eq!(found.collect::<Vec<_>>(), hidden, "{conditions:?}");
    }
}

/// The first rule of two, if only the second one is never used.
fn hides_the_second(model: &TargetModel, rules: &RuleSet) -> bool {
    let warnings = WorkList::new(model, rules).unwrap().warnings;
    let never = "it is never used: there is always a better way without it";
    let mut hidden = warnings.iter().filter(|w| w.text.starts_with(never));
    let first = hidden.next().map(|warning| &*warning.rule);
    assert!(matches!(first, None | Some("second")) && hidden.next().is_none());
    first.is_some()
}

/// Q637, Q641 and Q642: what a rule must be able to do so that another one is never used.
#[test]
fn a_rule_hides_another_one_only_where_it_can_be_used() {
    let set = |model: &TargetModel, pattern: &str, rules: [&str; 2]| {
        let [first, second] = rules;
        let text =
            format!("select first\n{pattern}\n{first}\n\nselect second\n{pattern}\n{second}\n");
        let mut set = RuleSet::parse(model, &text).unwrap();
        for rule in &mut set.rules {
            rule.moves_sp = Some(StackPointer::May);
        }
        set
    };
    toymin().with(|model| {
        let hides = |rules| hides_the_second(model, &set(model, "(add $a $b)", rules));
        // The value in between is never in the stack pointer, but nobody around the rule sees it.
        let copied = "MOV rd=$t ra=$a\nADD rd=$dst ra=$t rb=$b";
        assert!(hides([copied, copied]));
        // Better, but both copies are there at the same time.
        let two = "MOV rd=$t ra=$a\nMOV rd=$u ra=$b\nADD rd=$dst ra=$t rb=$u";
        let long = "MOV rd=$t ra=$a\nMOV rd=$u ra=$t\nMOV rd=$v ra=$u\nADD rd=$dst ra=$v rb=$b";
        assert!(!hides([two, long]));
        assert!(hides([two, two]));
        assert!(hides([copied, two]));

        // Whether the result can be the stack pointer. The operands can be, in both rules (Q642).
        use StackPointer::{May, MustNot, Unknown};
        for (first, second, is_hidden) in [
            (MustNot, May, false),
            (Unknown, May, false),
            (MustNot, MustNot, true),
            (Unknown, Unknown, true),
            (May, MustNot, true),
        ] {
            let mut rules = set(model, "(add $a $b)", [copied, copied]);
            rules.rules[0].moves_sp = Some(first);
            rules.rules[1].moves_sp = Some(second);
            let hides = hides_the_second(model, &rules);
            assert_eq!(hides, is_hidden, "{first:?} {second:?}");
        }

        // Only operands.
        let store = "SW rs=$b imm=0 ra=$a";
        let hides = |rules| hides_the_second(model, &set(model, "(store32 $a $b)", rules));
        assert!(hides([store, store]));
    });
    // `SETLR` and `MOVLR` write and read `r3`. So `$a` can be there, except if something reads it
    // after that.
    toyshort_with_implicit_r3().with(|model| {
        let hides = |rules| hides_the_second(model, &set(model, "(copy $a)", rules));
        let (again, once) = (
            "SETLR rs=$a\nMOV rd=$dst rs=$a",
            "SETLR rs=$a\nMOVLR rd=$dst",
        );
        assert!(!hides([again, once]));
        assert!(hides([again, again]) && hides([once, once]));

        // All inputs count, and not only the first one. What is read after the `SETLR` cannot be in
        // `r3`.
        let hides = |rules| hides_the_second(model, &set(model, "(store32 $a $b)", rules));
        let store = "SW rs=$b imm=0 rb=$a\n";
        let neither = format!("CMP rs=$a rb=$b\n{store}SETLR rs=$a");
        let [a, b, both] = [
            "SETLR rs=$b\nCMP rs=$a rb=$a",
            "SETLR rs=$a\nCMP rs=$b rb=$b",
            "SETLR rs=$a\nCMP rs=$a rb=$b",
        ]
        .map(|last| format!("{store}{last}"));
        for rule in [&a, &b, &both, &neither] {
            assert!(hides([&neither, rule]), "{rule}");
        }
        assert!(hides([&both, &both]));
        for rule in [&a, &b] {
            assert!(
                !hides([&both, rule]),
                "its other input can be in `r3`: {rule}"
            );
            assert!(!hides([rule, &neither]), "one of its inputs cannot: {rule}");
        }
    });
}

/// Q651: the last resort of the `select` inside `second`, the opposite one, costs 3 cycles with the
/// addition. So `second` is useless with 4, also beside `general`, which costs 5. Here the constant
/// does not count for `second`, because its rule cannot write the stack pointer (Q650).
#[test]
fn a_cheaper_last_resort_hides_a_rule_beside_all_rules() {
    let others = "select opposite\n(select (eq $a #c) $b $c)\nSFNEI ra=$a imm=c\n\
                  CMOV rd=$dst ra=$c rb=$b\n\n\
                  select sum\n(add $a $b)\nADD rd=$dst ra=$a rb=$b\n\n";
    let constant = "select constant\n(value #c)\nMOVHI rd=$t imm=zext(c + 32768 >> 16, 16)\n\
                    XORI rd=$dst ra=$t imm=c\n\n";
    let general = "select general\n(select (ne $a $b) $c $d)\nSFEQ ra=$b rb=$a\n\
                   CMOV rd=$dst ra=$d rb=$c\n\n";
    let second = "select second\n(add (select (ne $a #c) $b $c) $d)\nSFEQI ra=$a imm=c\n\
                  CMOV rd=$t ra=$c rb=$b\nADD rd=$u ra=$t rb=$d\nORI rd=$dst ra=$u imm=0\n\n";
    (isa_or1k::machine(), isa_or1k::abi::abi()).with(|model| {
        for rules in [
            vec![others, second],
            vec![others, constant, general, second],
        ] {
            let mut rules = RuleSet::parse(model, &rules.concat()).unwrap();
            for rule in &mut rules.rules {
                rule.moves_sp = Some(match rule.name == "constant" {
                    true => StackPointer::MustNot,
                    false => StackPointer::May,
                });
            }
            assert!(hides_the_second(model, &rules));
        }
    });
}

/// Q643: a `rewrite` needs the rules for its result. If they do not count, there is no way at all,
/// and that is not a better one.
#[test]
fn a_rewrite_is_only_hidden_by_another_way() {
    let rewrite = "rewrite second\n(shl $a 1)\n(add $a $a)\n\n";
    let first = "select first\n(shl $a 1)\nADD rd=$dst ra=$a rb=$a\n\n";
    // Needs an additional register, so it does not count for the rewrite, which has none.
    let sum = "select sum\n(add $a $b)\nMOV rd=$t ra=$a\nMOV rd=$u ra=$b\n\
               ADD rd=$dst ra=$t rb=$u\n\n";
    toymin().with(|model| {
        for (rules, is_hidden) in [
            (vec![sum, rewrite], false),
            (vec![sum, first, rewrite], true),
        ] {
            let rules = RuleSet::parse(model, &rules.concat()).unwrap();
            assert_eq!(hides_the_second(model, &rules), is_hidden);
        }
    });
}

#[test]
fn effects_besides_the_result() {
    fails(
        toymin(),
        "select wrong\n (load32 $a)\n LW rd=$dst imm=0 ra=$a\n SW rs=$a imm=0 ra=$a",
        "it changed other memory",
    );
    fails(
        toyshort(),
        "select wrong\n (add $a $b)\n ADDSP imm=8\n ADD rd=$a -> $dst rs=$b",
        "it changes `sp`",
    );
}

/// The prologue of a function saves the return address, so no rule may change its register.
#[test]
fn values_beside_the_return_address() {
    let error =
        |text: &str| toyshort().with(|model| RuleSet::parse(model, text).map(|_| ()).unwrap_err());
    let reason = "`lr` has the return address, and a rule cannot use it for a value in between";
    let changed = format!("`SETLR`: it changes `lr`. {reason}");
    let store = "select wrong\n (store32 (add $a #c) $v)\n if c == 64\n";
    for (instructions, expected) in [
        // This stopped the compiler at every function that calls another one.
        (
            "LDPC rd=$t target=pool(c)\n SETLR rs=$t\n MOVLR rd=$u\n ADD rd=$u -> $w rs=$a\n \
             SW rs=$v imm=0 rb=$w",
            &*changed,
        ),
        // The same without anybody who reads it.
        ("SETLR rs=$v\n SW rs=$v imm=c rb=$a", &changed),
    ] {
        let error = error(&format!("{store} {instructions}"));
        assert!(error.contains(expected), "{error}");
    }
    let through = "select wrong\n (copy $a) -> lr\n SETLR rs=$a\n MOVLR rd=$x\n SETLR rs=$x";
    let error = error(through);
    assert!(error.contains(&format!("`MOVLR`: {reason}")), "{error}");
    // With operands that name it. The first instruction may read what the pattern names.
    let named = |more: &str| {
        let text = format!("select named\n (add r15 $a) -> r15\n ADD rd=r15 ra=r15 rb=$a\n {more}");
        toymin().with(|model| RuleSet::parse(model, &text).map(|_| ()))
    };
    assert_eq!(named(""), Ok(()));
    let error = named("MOV rd=$t ra=r15").unwrap_err();
    assert!(
        error.contains("`MOV`: `r15` has the return address"),
        "{error}"
    );

    // Until the result is there, the register still has the operand of the pattern.
    let late = "select late\n (add r15 $a) -> r15\n MOV rd=$t ra=$a\n ADD rd=r15 ra=r15 rb=$t";
    toymin().with(|model| RuleSet::parse(model, late).map(|_| ()).unwrap());

    // As the result, and as an operand of the pattern.
    let copies = "select to\n (copy $a) -> lr\n SETLR rs=$a\n\n\
                  select from\n (copy lr)\n MOVLR rd=$dst\n";
    toyshort().with(|model| {
        RuleSet::parse(model, copies).unwrap();
        // A call sets it too. It is no rule.
        let ReturnAddress::Register(lr) = model.abi.registers.return_address else {
            panic!("toyshort has a register for it");
        };
        let call = &model.instructions[model.idioms.call.last().unwrap().form];
        let mut writes = call.implicit.iter();
        assert!(writes.any(|(register, access)| *register == lr && access.write != Write::Never));
    });
}

/// An instruction can change a register by itself only if the ABI lets every function do so.
#[test]
fn registers_that_the_abi_protects() {
    for (target, instructions, register, protection, reason) in [
        (
            toyshort(),
            "CMP rs=$a rb=$a\n MOV rd=$dst rs=$a",
            "flag_c",
            Preservation::Reserved,
            "`CMP`: it changes `flag_c`",
        ),
        // Q626: nothing restores a flag at the end of a function.
        (
            toyshort(),
            "CMP rs=$a rb=$a\n MOV rd=$dst rs=$a",
            "flag_c",
            Preservation::Callee,
            "`CMP`: it changes `flag_c`",
        ),
        (
            toyshort_with_implicit_r3(),
            "SETLR rs=$a\n MOV rd=$dst rs=$a",
            "r3",
            Preservation::Callee,
            "`SETLR`: it changes `r3`",
        ),
    ] {
        let text = format!("select copy\n (copy $a)\n {instructions}");
        let (machine, mut abi) = target;
        let parse = |abi: &Abi| {
            let model = TargetModel::derive(&machine, abi).unwrap();
            RuleSet::parse(&model, &text).map(|_| ())
        };
        assert_eq!(parse(&abi), Ok(()));
        let mut roles = abi.registers.roles.iter_mut();
        let role = roles.find(|role| role.name == register).unwrap();
        assert_eq!(role.preservation, Preservation::Caller);
        role.preservation = protection;
        let error = parse(&abi).unwrap_err();
        assert!(error.contains(reason), "{error}");
    }
}

/// Also if the PC is where the rule has its result.
#[test]
fn an_operand_cannot_be_the_pc() {
    for place in ["", " -> pc"] {
        let text = format!("select wrong\n (copy $a){place}\n MOV_R rd=pc rm=$a");
        fails(arm(), &text, "`MOV_R`: it writes the PC");
    }
}

/// The text says why, because a person or an LLM that writes a rule reads it.
#[test]
fn effects_that_the_isa_does_not_describe() {
    fn refused(target: impl Target, instructions: &str, name: &str, effect: &str) {
        let expected = format!(
            "line 1: wrong: `{name}` cannot be used in a rule. It has an effect that the ISA \
             specification does not describe: it {effect}. A proof would ignore this effect."
        );
        let text = format!("select wrong\n (add $a $b)\n {instructions}");
        fails(target, &text, &expected);
    }
    refused(
        arm(),
        "SWP rd=$dst rm=$a rn=$b",
        "SWP",
        "locks the memory bus between the load and the store",
    );
    refused(
        arm(),
        "MULS rd=$dst rm=$a rs=$b",
        "MULS",
        "sets the carry flag to a meaningless value",
    );
    // Also if it is not the first instruction, and if nothing else is wrong.
    let riscv = (isa_riscv::machine(), isa_riscv::abi::ilp32());
    refused(
        riscv,
        "ADD rd=$dst rs1=$a rs2=$b\n FENCE_TSO",
        "FENCE_TSO",
        "keeps the memory accesses before and after it in order, as other harts see them, except \
         that a load may still come before an earlier store",
    );
}

/// The only undefined cases of ARM are those of `ldm` and `stm`. If rules can use
/// lists of registers one day, they need rules that meet these cases, for the
/// random tester and the prover.
#[test]
fn no_rule_has_a_list_of_registers() {
    let model = arm();
    let mut lists = 0;
    for (form, facts) in model.syntax.forms.iter().zip(&model.instructions) {
        let name = &form.form.name;
        let mut operands = form.operands.iter().map(|operand| &operand.operand);
        match operands.find(|operand| operand.kind == OperandKind::RegisterList) {
            Some(list) => {
                lists += 1;
                let rule = format!("select load\n (load32 $a)\n {name} {}=1", list.name);
                fails(model, &rule, "rules cannot use register lists");
            }
            None => assert!(facts.undefined.is_empty(), "{name} has undefined cases"),
        }
    }
    assert_eq!(lists, 48);
}

/// They return from an exception, so QEMU's user mode checks them only partly or
/// not at all (docs/trust.md). The forms are found by what they encode, not by
/// their mark.
#[test]
fn no_arm_form_that_copies_the_saved_status_can_be_used() {
    let mut count = 0;
    for form in &arm().syntax.forms {
        let form = &form.form;
        let mut fixed = form.fixed.iter();
        let sets_flags =
            fixed.any(|(field, bits)| field == "set_flags" && bits.bits == [Bit::High]);
        if !form.name.contains("_PC") || !sets_flags {
            continue;
        }
        count += 1;
        let mut instruction = form.name.clone();
        for operand in &form.operands {
            let value = match &operand.kind {
                OperandKind::Register => "$a".into(),
                OperandKind::Names(names) => format!("{:?}", names[0].1),
                _ => "4".to_string(),
            };
            instruction += &format!(" {}={value}", operand.name);
        }
        fails(
            arm(),
            &format!("select wrong\n (add $a $b)\n {instruction}"),
            &format!(
                "`{}` cannot be used in a rule. It has an effect that the ISA specification does \
                 not describe: it copies the saved program status register (SPSR) to the CPSR",
                form.name
            ),
        );
    }
    assert_eq!(count, 126);
}

/// Rounding the address down changes nothing if it is aligned. The compiler keeps
/// other accesses if the machine allows them.
#[test]
fn unaligned_accesses_count_if_the_machine_allows_them() {
    let rule = "select load32\n (load32 $a)\n SRLI rd=$t ra=$a shamt=2\n \
                SLLI rd=$u ra=$t shamt=2\n LW rd=$dst imm=0 ra=$u";
    passes(toymin(), rule);
    let (mut machine, abi) = toymin();
    machine.strict_alignment = false;
    fails((machine, abi), rule, "for $a = 0x");
}

/// OpenRISC's `NOP` only holds 0, because a simulator can give every other number
/// a meaning.
#[test]
fn only_a_plain_nop_can_be_used() {
    let check = |nop: &str| {
        let or1k = (isa_or1k::machine(), isa_or1k::abi::abi());
        let text = format!(
            "select value\n (value @s)\n {nop}\n MOVHI rd=$h imm=reloc(\"hi\", @s)\n \
             ORI rd=$dst ra=$h imm=reloc(\"lo\", @s)"
        );
        check(or1k, &text)
    };
    assert_eq!(check("NOP imm=0"), Ok(()));
    let refused = |nop: &str, reason: &str| {
        let error = check(nop).expect_err(nop);
        assert!(error.contains(reason), "{nop}: {error}");
    };
    refused("NOP", "`NOP` needs operand `imm`");
    for nop in ["NOP imm=1", "NOP imm=0x8000"] {
        refused(nop, "`NOP`: the ISA does not allow it with these numbers");
    }
    refused(
        "NOP imm=reloc(\"lo\", @s)",
        "`imm` has no relocation for \"lo\"",
    );
    refused("NOP_K imm=0", "`NOP_K` cannot be used in a rule");
    refused("NOP_K imm=1", "`NOP_K` cannot be used in a rule");
}

/// A number is checked as soon as it is known, whatever the others are.
#[test]
fn numbers_without_constants_are_checked_with_the_rule() {
    fails(
        toymin(),
        "select add\n (add $a $b)\n ADDI rd=$dst ra=$a imm=1<<64",
        "`ADDI`: a shift by 64",
    );
    let add = |condition: &str| {
        format!(
            "select add\n (add $a #c)\n CMP_R rn=$a rm=$a\n \
             ADD_I_COND rd=$a -> $dst rn=$a imm=c cond={condition}"
        )
    };
    passes(arm(), &add("eq"));
    fails(
        arm(),
        &add("99"),
        "`ADD_I_COND`: the ISA does not allow it with these numbers",
    );
}

#[test]
fn two_results_and_byte_loads_on_arm() {
    passes(
        arm(),
        "
        select mul
          (mul $a $b)
          MUL rd=$dst rm=$a rs=$b

        select mulhu
          (mulhu $a $b)
          UMULL rdlo=$low rdhi=$dst rm=$a rs=$b
        ",
    );
    // `lsr` has no name for a distance of 0, and the field's value for 32 is 0.
    passes(
        arm(),
        "select shru\n (shru $a #c)\n LSR_I rd=$dst rm=$a amount=c",
    );
    fails(
        arm(),
        "select wrong\n (value #c)\n LDRB_I_PCREL rd=$dst offset=pool(c)",
        "is not the distance from the PC",
    );
}

/// Every way to put two operands that must differ into one register.
#[test]
fn registers_that_must_differ() {
    let same = |operands: &str, register: &str| {
        format!("operands {operands} must be different registers, but both use {register}")
    };
    let cases = [
        // The same fixed register.
        (
            "(add sp #c) -> sp",
            "MUL rd=sp rm=sp rs=sp",
            same("`rd` and `rm`", "`sp`"),
        ),
        // The same value.
        (
            "(mulhu $a $b)",
            "UMULL rdlo=$dst rdhi=$dst rm=$a rs=$b",
            same("`rdlo` and `rdhi`", "`$dst`"),
        ),
        // The same result for an operand that is also read.
        (
            "(mulhu $a $b)",
            "UMLAL rdlo=$a -> $dst rdhi=$b -> $dst rm=$a rs=$b",
            same("`rdlo` and `rdhi`", "`$dst`"),
        ),
    ];
    let model = arm();
    for (pattern, steps, reason) in cases {
        let rule = format!("select wrong\n {pattern}\n {steps}");
        let error = RuleSet::parse(model, &rule).expect_err("no instruction does this");
        assert!(error.contains(&reason), "{error}");
    }

    // On Lanai, a load that updates its base must not load its index.
    let lanai = || (isa_lanai::machine(), isa_lanai::abi::abi());
    for form in ["LD_RRM_POST", "LD_RRM_PRE", "ULDB_RRM_POST"] {
        fails(
            lanai(),
            &format!("select wrong\n (add $a sp) -> sp\n {form} rs1=$a -> $t op=add rs2=sp rd=sp"),
            &same("`rs2` and `rd`", "`sp`"),
        );
    }
    // Nothing needs `$s` after the load, but LLVM must not load into its register.
    passes(
        lanai(),
        "select load32
          (load32 $a)
          SLI rd=$s imm=4
          LD_RRM_SH_POST rs1=$a -> $t op=sh rs2=$s rd=$dst",
    );

    // An operand's old value can also be another operand. LLVM copies it first,
    // so the registers still differ.
    let rules = "
        select conditional_product
          (select (eq $a $b) (mul $c $d) $c)
          CMP_R rn=$a rm=$b
          MUL_COND rd=$c -> $dst rm=$c rs=$d cond=eq

        select sum_of_products
          (add (mulhu $a $b) $a)
          MOV_I rd=$zero imm=0
          UMLAL rdlo=$zero -> $low rdhi=$a -> $dst rm=$a rs=$b

        select both_halves
          (add (mulhu $a $b) (mul $c 0))
          MOV_I rd=$zero imm=0
          UMLAL rdlo=$zero -> $low rdhi=$zero -> $dst rm=$a rs=$b
        ";
    let set = RuleSet::parse(model, rules).unwrap();
    for rule in &set.rules {
        test(model, rule, RUNS).unwrap();
    }

    // Nothing can keep two operands apart that are only read, unless both are fixed.
    let (mut machine, abi) = toymin();
    require_different(&mut machine, "add", ["ra", "rb"]);
    // The work list says so before anyone writes a rule with it.
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let list = WorkList::new(&model, &RuleSet::parse(&model, "").unwrap()).unwrap();
    // The others are jumps to a register.
    let names: Vec<_> = list.instructions.iter().map(|i| &*i.name).collect();
    assert_eq!(names, ["ADD", "JR", "CALLR"]);
    let add = &list.instructions[0];
    assert_eq!((add.name.as_str(), add.is_usable), ("ADD", true));
    let reason = "it needs two different registers for `ra` and `rb`, which it only reads. A rule \
                  can use it only with two fixed registers. LLVM cannot keep two values apart, \
                  because both can be the same one";
    assert_eq!(add.reason, reason);
    let rule = |pattern: &str, a: &str, b: &str| {
        format!("select add\n (add {pattern})\n ADD rd=$dst ra={a} rb={b}")
    };
    passes(&model, &rule("sp r5", "sp", "r5"));
    let same = same("`ra` and `rb`", "`r5`");
    fails(&model, &rule("r5 r5", "r5", "r5"), &same);
    let reason = format!("`ADD`: {reason}");
    for (pattern, a, b) in [
        ("$a $b", "$a", "$b"),
        ("sp $b", "sp", "$b"),
        ("$a sp", "$a", "sp"),
    ] {
        fails(&model, &rule(pattern, a, b), &reason);
    }
}

/// A form can lose its access to memory whatever a rule writes, if the register that
/// never changes is part of its encoding.
#[test]
fn the_work_list_names_lost_accesses() {
    let (machine, abi) = (isa_riscv::machine(), isa_riscv::abi::ilp32());
    let mut model = TargetModel::derive(&machine, &abi).unwrap();
    let reason = |model: &TargetModel| {
        let list = WorkList::new(model, &RuleSet::parse(model, "").unwrap()).unwrap();
        let mut instructions = list.instructions.into_iter();
        let load = instructions.find(|instruction| instruction.name == "LW")?;
        assert!(!load.is_usable);
        Some(load.reason)
    };
    assert_eq!(reason(&model), None);
    let mut forms = model.syntax.forms.iter_mut();
    let load = forms.find(|form| form.form.name == "LW").unwrap();
    let mut operands = load.operands.iter();
    let rd = operands.position(|o| o.operand.name == "rd").unwrap();
    let last = load.pattern.len() - 1;
    for bit in load.operands.remove(rd).bits {
        load.pattern.bits[last - bit] = Bit::Low;
    }
    let expected = model::lost_access(load);
    assert_eq!(reason(&model), Some(expected));
}

/// A remembered answer never counts for the same instruction with other registers.
#[test]
fn many_rules_are_refused_for_their_own_reasons() {
    let (machine, abi) = (isa_riscv::machine(), isa_riscv::abi::ilp32());
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let refusals = Refusals::new(&model);
    let mut form = model.syntax.forms.iter().map(|form| form.form.name == "LW");
    let load = form.position(|is_load| is_load).unwrap();
    let lost = model::lost_access(&model.syntax.forms[load]);
    let [add, load] = ["ADD rd=$y rs1=$a rs2=$b", "LW rd=$x rs1=$a offset=0"];
    // Also if a later instruction loses the access.
    for (index, first) in [[load, add], [add, load]].into_iter().enumerate() {
        let first = first.join("\n ");
        let text = format!("select it\n (add $a $b)\n {first}\n ADD rd=$dst rs1=$a rs2=$b");
        let good = RuleSet::parse(&model, &text).unwrap().rules.remove(0);
        // Reading the text would refuse this one.
        let mut wrong = good.clone();
        let Action::Select(steps) = &mut wrong.action else {
            unreachable!("it has instructions");
        };
        steps[index].operands[0] = Operand::Register {
            input: None,
            output: model.abi.registers.zero().map(Place::Fixed),
        };
        for _ in 0..2 {
            assert_eq!(refusals.refusal(&good), Ok(None));
            assert_eq!(refusals.refusal(&wrong), Ok(Some(lost.clone())));
        }
    }
}

/// The list never offers an instruction that no rule can use, and gives the same reason
/// as the error for a rule that uses it. Jumps to a label stay usable.
#[test]
fn the_work_list_names_what_no_rule_can_use() {
    let label = "it jumps, but not to a label";
    let lists = "rules cannot use register lists";
    let toymin = toymin();
    toymin.with(|model| {
        check_unusable(
            model,
            &[("JR ra=$a", label), ("CALLR ra=$a", label)],
            &["BEQ", "CALL", "LW"],
        );
    });
    let unusable = [
        ("BX rn=$a", label),
        ("LDR_I_PC rn=$a offset=0", label),
        ("LDM rn=$a list=1", lists),
        ("STM_WB rn=$a -> $dst list=1", lists),
    ];
    check_unusable(arm(), &unusable, &["B", "BL", "BL_COND", "LDR_I", "STR_I"]);
}

fn check_unusable(model: &TargetModel, unusable: &[(&str, &str)], usable: &[&str]) {
    let list = WorkList::new(model, &RuleSet::parse(model, "").unwrap()).unwrap();
    let find = |name: &str| {
        assert!(
            model.syntax.forms.iter().any(|f| f.form.name == name),
            "{name}"
        );
        list.instructions.iter().find(|i| i.name == name)
    };
    for (step, reason) in unusable {
        let found = find(step.split(' ').next().unwrap()).unwrap();
        assert_eq!(
            (found.is_usable, &*found.reason),
            (false, *reason),
            "{step}"
        );
        for pattern in ["(add $a $b)", "(branch (eq $a $b) @l)"] {
            let error = RuleSet::parse(model, &format!("select x\n {pattern}\n {step}"));
            let error = error.unwrap_err();
            assert!(error.contains(reason), "{step}: {error}");
        }
    }
    for name in usable {
        assert!(find(name).is_none_or(|i| i.is_usable), "{name}");
    }
}

/// What the compiler can use after LLVM has expanded pseudo-instructions depends on
/// the roles of registers.
#[test]
fn rules_after_expansion() {
    let text = include_str!("../../../tests/unproved-rules/toyshort.rules");
    let instead_of = |names: &[&str], rules: &str| {
        let is_named = |rule: &&str| rule.lines().any(|line| names.contains(&line));
        let others = text.split("\n\n").filter(|rule| !is_named(rule));
        format!("{}\n\n{rules}\n", others.collect::<Vec<_>>().join("\n\n"))
    };
    let (machine, abi) = toyshort();
    let list = |abi: &Abi, text: &str| {
        let model = TargetModel::derive(&machine, abi).unwrap();
        (missing(&model, text), warnings(&model, text))
    };

    // LLVM follows where every flag is in use.
    let with_flags = "select copy_with_flags\n (copy $a)\n MOV rd=$dst rs=$a\n CMP rs=$a rb=$a\n\n";
    let copy = instead_of(&["select copy"], with_flags);
    assert_eq!(list(&abi, &copy).0, [""; 0]);

    // A rule that always comes later is needed all the same if the first one
    // cannot be used everywhere.
    let clean = "select copy_twice\n (copy $a)\n MOV rd=$t rs=$a\n MOV rd=$dst rs=$t\n\n";
    let is_unused = |others: &[&str], rules: [&str; 2], name: &str| {
        let (_, warnings) = list(&abi, &instead_of(others, &rules.concat()));
        warnings.iter().any(|warning| warning.rule == name)
    };
    // Without this rule, a copy by adding 0 is dearer.
    let others = ["select copy", "select add_constant"];
    assert!(!is_unused(&others, [with_flags, clean], "copy_twice"));
    assert!(is_unused(&others, [clean, with_flags], "copy_with_flags"));
    // With it, that is the cheapest way, and as possible everywhere as `copy_twice` (Q651).
    assert!(is_unused(&others[..1], [with_flags, clean], "copy_twice"));

    // A far jump borrows two registers. The first that its instruction can name gets the
    // address, here `r4`. In a function with a frame pointer, that one is not borrowed.
    let one = |register: &str| {
        format!(
            "select symbol_{register}\n (value @s) -> {register}\n \
             LDPC rd={register} target=pool(@s)\n\n"
        )
    };
    let any = "select symbol\n (value @s)\n LDPC rd=$t target=pool(@s)\n \
         MOV rd=$u rs=$t\n MOV rd=$dst rs=$u\n\n";
    let symbols = |rules: &str| {
        let rules = [any, rules].concat();
        instead_of(&["select symbol", "select symbol_with_flags"], &rules)
    };
    let mut fp_first = abi.clone();
    fp_first.registers.roles[..8].rotate_right(1);
    let far_jump = "the address of a far jump";
    assert_eq!(list(&abi, &symbols(&one("r4"))).0, [""; 0]);
    // Then a copy brings it from the other register to `r4`.
    assert_eq!(list(&abi, &symbols(&one("r0"))).0, [""; 0]);
    assert_eq!(list(&abi, &symbols(&one("r7"))).0, [far_jump]);
    assert_eq!(list(&fp_first, &symbols(&one("r4"))).0, [far_jump]);
    assert_eq!(list(&fp_first, &symbols(&one("r7"))).0, [far_jump]);
    let both = [one("r4"), one("r7")].concat();
    assert_eq!(list(&fp_first, &symbols(&both)).0, [""; 0]);
}

/// A copy inside a pseudo-instruction has no free register. What comes after it has
/// them again.
#[test]
fn copies_inside_a_rule_keep_free_registers() {
    let model = arm();
    // `$t` is needed again after the third instruction has changed it.
    let text = "select copy\n (copy $a)\n MOV_R rd=$dst rm=$a\n\n\
         select add\n (add $a #c)\n LDR_I_PCREL rd=$t offset=pool(c)\n CMP_R rn=$t rm=$t\n \
         ADD_R_COND rd=$t -> $sum rn=$t rm=$a cond=eq\n ADD_R rd=$dst rn=$sum rm=$t\n\n\
         select load\n (load32 $a)\n LDR_I rd=$t rn=$a offset=0\n MOV_R rd=$dst rm=$t\n";
    let set = marked(model, text);
    let compiler = Compiler::new(model, &set).unwrap();
    let registers = model.abi.registers.roles.iter().map(|role| role.register);
    let registers: Vec<_> = registers.filter(|r| model.is_allocatable(*r)).collect();
    let [base, result, free @ ..] = &*registers else {
        panic!("too few registers");
    };
    let load = Operation::Load {
        bits: 32,
        signed: false,
    };
    let base = Tree::Value(Register::Physical(*base));
    let address = Tree::operation(
        Operation::Binary(Binary::Add),
        [base, Tree::Constant(Number::Literal(70000))],
    );
    let compiles = |count: usize| {
        let free = Free::Only(free[..count].to_vec(), Stage::BeforeExpansion);
        let tree = Tree::operation(load, [address.clone()]);
        let answer = compiler.select(&[true; 3], tree, 0, None, Some(*result), &free);
        answer.unwrap().failed.is_empty()
    };
    // The address, two values of the addition, and one of the load.
    assert!(!compiles(3));
    assert!(compiles(4));
}

/// Whether these rules can do an operation with two registers after register
/// allocation. Everything is the index of a register of the ABI.
fn compiles_late(
    model: &TargetModel,
    rules: &[&str],
    operation: impl Fn([Tree; 2]) -> Tree,
    result: Option<usize>,
    free: &[usize],
) -> bool {
    let result = result.map(|index| allocatable(model)[index]);
    compiles_late_to(model, rules, operation, result, free)
}

fn allocatable(model: &TargetModel) -> Vec<ArchitecturalRegister> {
    let registers = model.abi.registers.roles.iter().map(|role| role.register);
    registers.filter(|r| model.is_allocatable(*r)).collect()
}

/// The same for any register as the result.
fn compiles_late_to(
    model: &TargetModel,
    rules: &[&str],
    operation: impl Fn([Tree; 2]) -> Tree,
    result: Option<ArchitecturalRegister>,
    free: &[usize],
) -> bool {
    let set = marked(model, &rules.join("\n\n"));
    let compiler = Compiler::new(model, &set).unwrap();
    let registers = allocatable(model);
    let values = [0, 1].map(|index| Tree::Value(Register::Physical(registers[index])));
    let free = free.iter().map(|index| registers[*index]).collect();
    let free = Free::Only(free, Stage::BeforeExpansion);
    let used = vec![true; set.rules.len()];
    let answer = compiler.select(&used, operation(values), 0, None, result, &free);
    answer.unwrap().failed.is_empty()
}

fn subtraction(values: [Tree; 2]) -> Tree {
    Tree::operation(Operation::Binary(Binary::Sub), values)
}

/// A rule also serves the comparison that is the same with swapped operands, and
/// no other one.
#[test]
fn rules_serve_swapped_comparisons() {
    let lts = "select lts\n (lts $a $b)\n MOV_I rd=$zero imm=0\n CMP_R rn=$a rm=$b\n \
         MOV_I_COND rd=$zero -> $dst imm=1 cond=lt";
    let compiles = |comparison| {
        let compare = |values| Tree::operation(Operation::Compare(comparison), values);
        compiles_late(arm(), &[lts], compare, Some(2), &[3])
    };
    assert!(compiles(Comparison::LessSigned));
    assert!(compiles(Comparison::GreaterSigned));
    assert!(!compiles(Comparison::GreaterEqualSigned));
    assert!(!compiles(Comparison::GreaterUnsigned));
}

/// A value that a replacement uses twice is calculated once, in a register. So no
/// rule can take it into its own instructions.
#[test]
fn rewrites_share_values() {
    // It is not right, but only the registers matter here.
    let rewrite = "rewrite sub\n (sub $a $b)\n (xor (and $a $b) (and $a $b))";
    let and = "select and\n (and $a $b)\n AND_R rd=$dst rn=$a rm=$b";
    let xor = "select xor\n (xor $a $b)\n EOR_R rd=$dst rn=$a rm=$b";
    let not = "select not\n (xor $a -1)\n MVN_R rd=$dst rm=$a";
    let and_not = "select and_not\n (and (xor $a -1) $b)\n BIC_R rd=$dst rn=$b rm=$a";
    let difference = |[a, b]: [Tree; 2]| {
        let ones = Tree::constant(Number::Literal(-1)).unwrap();
        subtraction([
            Tree::operation(Operation::Binary(Binary::Xor), [a, ones]),
            b,
        ])
    };
    let compiles =
        |rules: &[&str], free: &[usize]| compiles_late(arm(), rules, difference, Some(2), free);
    let without = [rewrite, and_not, not, xor];
    let all = [rewrite, and_not, not, xor, and];
    // `and_not` does not fit any more, because its operand is in a register.
    assert!(!compiles(&without, &[3, 4, 5]));
    // One for the shared value, and two for the operands of `xor`.
    assert!(compiles(&all, &[3, 4, 5]));
    assert!(!compiles(&all, &[3, 4]));
}

/// A `select` can have a defined result although the value that it does not choose
/// is undefined. So a rewrite of it calculates every value first, also one that it
/// uses once. No other operation has this property.
#[test]
fn rewrites_of_a_select_calculate_all_values() {
    // They are not right, but only the registers matter here.
    let select = "rewrite select\n (select (eq $a $b) $c $b)\n (xor $c $b)";
    let sub = "rewrite sub\n (sub $c $b)\n (xor $c $b)";
    let and = "select and\n (and $a $b)\n AND_R rd=$dst rn=$a rm=$b";
    let xor = "select xor\n (xor $a $b)\n EOR_R rd=$dst rn=$a rm=$b";
    let both = "select both\n (xor (and $a $b) $c)\n AND_R rd=$t rn=$a rm=$b\n \
         EOR_R rd=$dst rn=$t rm=$c";
    let conjunction = |values: [Tree; 2]| Tree::operation(Operation::Binary(Binary::And), values);
    let choice = |[a, b]: [Tree; 2]| {
        let equal = Tree::operation(Operation::Compare(Comparison::Eq), [a.clone(), b.clone()]);
        let chosen = conjunction([a, b.clone()]);
        Tree::operation(Operation::Select, [equal, chosen, b])
    };
    let difference = |[a, b]: [Tree; 2]| subtraction([conjunction([a, b.clone()]), b]);
    let free = &[3, 4];
    assert!(!compiles_late(
        arm(),
        &[select, both, xor],
        choice,
        Some(2),
        free
    ));
    assert!(compiles_late(
        arm(),
        &[select, both, xor, and],
        choice,
        Some(2),
        free
    ));
    assert!(compiles_late(
        arm(),
        &[sub, both, xor],
        difference,
        Some(2),
        free
    ));

    // The `select` can be anywhere in the pattern.
    let sum = "rewrite sum\n (add (select (eq $a $b) $c $b) $b)\n (xor $c $b)";
    let around = |[a, b]: [Tree; 2]| {
        Tree::operation(Operation::Binary(Binary::Add), [choice([a, b.clone()]), b])
    };
    assert!(!compiles_late(
        arm(),
        &[sum, both, xor],
        around,
        Some(2),
        free
    ));
    assert!(compiles_late(
        arm(),
        &[sum, both, xor, and],
        around,
        Some(2),
        free
    ));
}

/// Before a pseudo-instruction, LLVM copies a register of the pattern that it
/// changes. Its own instructions then need no other copy.
#[test]
fn a_changed_register_is_copied_once() {
    let sub = "select sub\n (sub $a $b)\n CMP_R rn=$a rm=$b\n \
         SUB_R_COND rd=$a -> $dst rn=$a rm=$b cond=eq";
    // Between the instructions of the other rule, this one would destroy flags.
    let copy = "select copy\n (copy $a)\n MOV_R rd=$dst rm=$a\n CMP_R rn=$a rm=$a";
    let compiles =
        |rules: &[&str], result| compiles_late(arm(), rules, subtraction, Some(result), &[]);
    assert!(compiles(&[sub], 0));
    assert!(!compiles(&[sub], 2));
    assert!(compiles(&[sub, copy], 2));
    // The copy would destroy `$b`.
    assert!(!compiles(&[sub, copy], 1));
}

/// LLVM keeps more registers of a pseudo-instruction apart than its instructions
/// need.
#[test]
fn a_pseudo_instruction_keeps_registers_apart() {
    // `$dst` must not be `$b`, so LLVM does not let it be `$a` either.
    let sub = "select sub\n (sub $a $b)\n MOV_R rd=$t rm=$a\n CMP_R rn=$t rm=$t\n \
         SUB_R_COND rd=$t -> $dst rn=$t rm=$b cond=eq";
    let compiles = |result| compiles_late(arm(), &[sub], subtraction, Some(result), &[3]);
    assert!(!compiles(0));
    assert!(!compiles(1));
    assert!(compiles(2));
}

/// Registers of a rule that share an operand of the pseudo-instruction are one
/// register. If it is the stack pointer, it must keep its value while the rule
/// needs it, and each instruction must be able to name it.
#[test]
fn registers_of_one_operand_are_the_same() {
    let model = arm();
    let sp = model.abi.registers.stack_pointer;
    let compiles = |instructions: &str, result, free: &[usize]| {
        let rule = format!(
            "select add\n (add sp #c)\n {instructions}\n \
             ADD_I_COND rd=$t -> $dst rn=$t imm=c cond=eq"
        );
        let sum = |_| {
            let number = Tree::constant(Number::Literal(8)).unwrap();
            Tree::operation(
                Operation::Binary(Binary::Add),
                [Tree::Value(Register::Physical(sp)), number],
            )
        };
        compiles_late_to(model, &[&rule], sum, result, free)
    };
    let other = Some(model.abi.registers.roles[2].register);
    let copied = "MOV_R rd=$t rm=sp\n CMP_R rn=$t rm=$t";
    assert!(compiles(copied, Some(sp), &[]));
    assert!(compiles(copied, other, &[]));
    let overwritten = "MOV_I rd=$t imm=0\n CMP_R rn=sp rm=sp";
    assert!(!compiles(overwritten, Some(sp), &[3]));
    assert!(compiles(overwritten, other, &[]));
    let multiplied = "MOV_I rd=$one imm=1\n MUL rd=$t rm=sp rs=$one\n CMP_R rn=$one rm=$one";
    assert!(!compiles(multiplied, Some(sp), &[3, 4]));
    assert!(compiles(multiplied, other, &[3]));
}

/// Each instruction must be able to name the register, also one that uses it for another
/// value of the rule.
#[test]
fn registers_of_one_operand_can_be_named_by_all() {
    let rule = "select add\n (add $a $b)\n MOV_R rd=$t rm=$a\n CMP_R rn=$t rm=$t\n \
                ADD_R_COND rd=$t -> $dst rn=$t rm=$b cond=eq";
    let sum = |values| Tree::operation(Operation::Binary(Binary::Add), values);
    // `$dst` is in the third register. `$t` is there too.
    let compiles = |model: &TargetModel| compiles_late(model, &[rule], sum, Some(2), &[]);
    assert!(compiles(arm()));
    let (mut machine, abi) = (isa_arm::machine(), isa_arm::abi::aapcs32());
    let third = allocatable(arm())[2].identifier;
    let others = (0..16).filter(|number| *number != third);
    let others = field_in("rd_addr", others.map(|number| format!("{number:04b}")));
    for form in &mut instruction(&mut machine, "move_s0_reg_op2").forms {
        form.when = and([form.when.clone(), others.clone()]);
    }
    assert!(!compiles(&TargetModel::derive(&machine, &abi).unwrap()));
}

/// Without a free register, a rule that needs one leaves the operation to the next rule.
#[test]
fn rules_that_need_no_register_come_later() {
    let two = "select sub_twice\n (sub $a $b)\n MOV_R rd=$t rm=$b\n SUB_R rd=$dst rn=$a rm=$t";
    // The comparisons only make it longer than the other rule, which is then tried first.
    let one = "select sub\n (sub $a $b)\n CMP_R rn=$a rm=$b\n CMP_R rn=$a rm=$b\n \
               SUB_R rd=$dst rn=$a rm=$b";
    let compiles =
        |rules: &[&str], free: &[usize]| compiles_late(arm(), rules, subtraction, Some(2), free);
    assert!(compiles(&[two], &[3]));
    assert!(!compiles(&[two], &[]));
    assert!(compiles(&[two, one], &[]));
}

/// Before the first instruction of a rule, none of its values is in flags yet.
#[test]
fn the_first_copy_can_change_flags() {
    let (machine, abi) = toyshort();
    let model = TargetModel::derive(&machine, &abi).unwrap();
    // `$a` is needed again, so LLVM does not copy it before the pseudo-instruction.
    let first = "select branch\n (branch (eq $a $b) @l)\n SUB rd=$a -> $t rs=$b\n \
         CMP rs=$a rb=$b\n BEQ target=@l";
    let second = "select branch\n (branch (eq $a $b) @l)\n CMP rs=$a rb=$b\n \
         SUB rd=$a -> $t rs=$b\n MOV rd=$u rs=$a\n BEQ target=@l";
    let copy = "select copy\n (copy $a)\n MOV rd=$dst rs=$a\n CMP rs=$a rb=$a";
    let branch = |values| {
        let equal = Tree::operation(Operation::Compare(Comparison::Eq), values);
        Tree::operation(Operation::Branch, [equal, Tree::Label])
    };
    let compiles = |rules: &[&str]| compiles_late(&model, rules, branch, None, &[2, 3]);
    assert!(!compiles(&[first]));
    assert!(compiles(&[first, copy]));
    assert!(!compiles(&[second, copy]));
}

/// The result of a rule is not something that it changes besides its result.
#[test]
fn changes_leave_out_the_result() {
    let text = include_str!("../../../tests/unproved-rules/toyshort.rules");
    let (machine, abi) = toyshort();
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let set = RuleSet::parse(&model, text).unwrap();
    let changes = |name: &str| {
        let rule = set.rules.iter().find(|rule| rule.name == name);
        rule.unwrap().changes(&model)
    };
    assert_eq!(changes("copy_to_sp"), []);
    assert_eq!(changes("add_sp_to_sp"), []);
    assert_ne!(changes("symbol_with_flags"), []);
}

/// Changes an instruction so that two of its fields must differ.
fn require_different(machine: &mut Machine, name: &str, fields: [&str; 2]) {
    instruction(machine, name).forms[0].when = fields_differ(fields);
}

/// The test never chooses registers for which there is no instruction, and
/// still chooses the others.
#[test]
fn choices_keep_registers_different() {
    let model = arm();
    let text = "select mulhu\n (mulhu $a $b)\n UMULL rdlo=$low rdhi=$dst rm=$a rs=$b";
    let set = RuleSet::parse(model, text).unwrap();
    let registers = Registers::new(model, &set.rules[0]).unwrap();
    let mut distinct = registers.distinct().to_vec();
    distinct.iter_mut().for_each(|pair| pair.sort());
    distinct.sort();
    let expected = [["a", "dst"], ["a", "low"], ["dst", "low"]];
    assert_eq!(distinct, expected);
    let mut rng = StdRng::seed_from_u64(1);
    let compiler = choices::Compiler::new(model, &set.rules[0]);
    let mut shares_second_factor = [false; 2];
    for _ in 0..RUNS {
        let of_generator = registers.assign(&mut rng).unwrap();
        let of_tester = assign(&compiler, None, &mut rng).unwrap();
        for (choice, shares) in [of_generator, of_tester]
            .iter()
            .zip(&mut shares_second_factor)
        {
            for [a, b] in registers.distinct() {
                assert_ne!(choice[a], choice[b], "`${a}` and `${b}`");
            }
            *shares |= choice["dst"] == choice["b"];
        }
    }
    assert_eq!(shares_second_factor, [true; 2]);
}

/// Whether the test ever chooses registers for which `is_wanted` holds. The choices for
/// the cycles of a rule come from the generator's list, and must agree.
fn chooses(target: impl Target, text: &str, is_wanted: impl Fn(&Assignment) -> bool) -> bool {
    target.with(|model| {
        let set = RuleSet::parse(model, text).unwrap();
        let registers = Registers::new(model, &set.rules[0]).unwrap();
        let mut rng = StdRng::seed_from_u64(2);
        let of_generator = (0..20 * RUNS).any(|_| is_wanted(&registers.assign(&mut rng).unwrap()));
        let compiler = choices::Compiler::new(model, &set.rules[0]);
        let of_tester =
            (0..20 * RUNS).any(|_| is_wanted(&assign(&compiler, None, &mut rng).unwrap()));
        assert_eq!(of_tester, of_generator, "{text}");
        of_tester
    })
}

/// A result can replace an operand that the instruction also reads for another
/// one, if both are the same value.
#[test]
fn a_result_can_share_the_register_of_equal_operands() {
    // LLVM compiles `add i32 %y, %y` to `add r0, r0`.
    let add = "select add\n (add $a $b)\n ADD rd=$a -> $dst rs=$b";
    assert!(chooses(toyshort(), add, |r| r["a"] == r["b"] && r["a"] == r["dst"]));
    // The copy of `$a` would overwrite another value.
    assert!(!chooses(toyshort(), add, |r| r["a"] != r["b"] && r["b"] == r["dst"]));
    // They must differ, so LLVM copies the operand.
    let (mut machine, abi) = toyshort();
    require_different(&mut machine, "add", ["rd", "rs"]);
    assert!(!chooses((machine, abi), add, |r| r["b"] == r["dst"]));
}

/// LLVM can copy the old values of two results in either order.
#[test]
fn a_result_can_take_the_register_of_another_old_value() {
    let rule = "select sum\n (add (mulhu $a $b) $c)\n MOV_I rd=$zero imm=0\n \
                UMLAL rdlo=$zero -> $low rdhi=$c -> $dst rm=$a rs=$b";
    let crossed = |r: &Assignment| r["low"] == r["c"] && r["dst"] != r["c"];
    assert!(chooses(arm(), rule, crossed));
    passes(arm(), rule);
    // Here the instruction also reads `$c` in a register of its own.
    let rule = "select sum\n (add (mulhu $a $c) $c)\n MOV_I rd=$zero imm=0\n \
                UMLAL rdlo=$zero -> $low rdhi=$c -> $dst rm=$a rs=$c";
    assert!(!chooses(arm(), rule, |r| r["low"] == r["c"]));
    passes(arm(), rule);
}

/// The generated compiler applies rules to the stack pointer, so the test must
/// try it for the operands and the result, but not for other values.
#[test]
fn choices_include_the_stack_pointer() {
    let sp = arm().machine.isa.sp.register;
    let add = "select add\n (add $a #c)\n MOV_I rd=$t imm=c\n ADD_R rd=$dst rn=$t rm=$a";
    assert!(chooses(arm(), add, |r| r["a"] == sp && r["dst"] == sp));
    assert!(!chooses(arm(), add, |r| r["t"] == sp));
    // `$t` is in the register of `$dst`, which is needed before the last use of
    // `$a`.
    let late = "select add_late\n (add $a #c)\n LDR_I_PCREL rd=$t offset=pool(c)\n \
                CMP_R rn=$t rm=$t\n ADD_R_COND rd=$t -> $dst rn=$t rm=$a cond=eq";
    assert!(chooses(arm(), late, |r| r["a"] == sp && r["dst"] != sp));
    assert!(chooses(arm(), late, |r| r["a"] != sp && r["dst"] == sp));
    passes(arm(), late);
}

/// A value and a fixed register can be two operands that must differ.
#[test]
fn choices_differ_from_fixed_registers() {
    let sp = arm().machine.isa.sp.register;
    let rule = |factors| format!("select mul\n (mul $a sp)\n MUL rd=$dst {factors}");
    let is_sp = |r: &Assignment| r["dst"] == sp;
    assert!(chooses(arm(), &rule("rm=$a rs=sp"), is_sp));
    assert!(!chooses(arm(), &rule("rm=sp rs=$a"), is_sp));
}

/// A rule that never applies must not pass.
#[test]
fn unusable_rules() {
    fails(
        toymin(),
        "select never\n (value #c)\n if c < 0 && c > 0\n LUI rd=$dst imm=c",
        "applied to none",
    );
}

/// The compiler puts every such word in a place of its own. Random inputs can put it
/// where other memory is, and must not call the rule wrong for that.
#[test]
fn words_near_the_code_are_apart() {
    let difference = |second: &str| {
        format!(
            "select difference\n (sub #a {second})\n LDPC rd=$x target=pool(a)\n \
             LDPC rd=$y target=pool({})\n SUB rd=$x -> $dst rs=$y",
            second.trim_start_matches('#')
        )
    };
    for rule in [difference("#b"), difference("@s")] {
        passes(toyshort(), &rule);
        toyshort().with(|model| {
            let set = RuleSet::parse(model, &rule).unwrap();
            let inputs = test(model, &set.rules[0], RUNS).unwrap();
            let reason = "a word near the code is in the place of other memory";
            assert!(inputs.skips.contains_key(reason), "{inputs}");
        });
    }

    // Random inputs are too rarely like this one, so it is chosen.
    let text = |offset: &str| {
        format!(
            "select sum\n (add (load32 $a) #c)\n LDR_I_PCREL rd=$x offset=pool(c)\n \
             LDR_I rd=$y rn=$a offset={offset}\n ADD_R rd=$dst rn=$x rm=$y"
        )
    };
    let mistake = |offset: &str, word: u32| {
        let model = arm();
        let set = RuleSet::parse(model, &text(offset)).unwrap();
        let registers = &model.machine.isa.registers;
        let mut before = MachineState::default();
        for register in registers {
            let selector =
                BitWord::new(register.identifier.into(), register.identifier_width.into());
            let value = BitWord::new(0x1010, 32).value % (1 << register.width);
            before.write_register(selector, BitWord::new(value, register.width.into()));
        }
        // `$a` is the only one that is read before it is written.
        let names = ["x", "y", "a", "dst"].map(str::to_owned);
        let assignment = names.into_iter().zip(registers.iter().copied());
        let placements = (0..3).map(|index| Placement {
            address: 0x1000 + 4 * index,
            pool: (index == 0).then_some(word),
            ..Placement::default()
        });
        let case = Case {
            about: About::Rule,
            placements: placements.collect(),
            registers: Chosen::ForEachValue(assignment.collect()),
            values: [("a".to_owned(), 0x1010)].into(),
            constants: [("c".to_owned(), 5)].into(),
            addresses: BTreeMap::new(),
            before,
            unknown: vec![],
        };
        case.mistake(model, &set.rules[0]).unwrap()
    };
    passes(arm(), &text("0"));
    assert_eq!(mistake("0", 0x1010), None);
    // These inputs show mistakes otherwise.
    assert_eq!(mistake("0", 0x1020), None);
    assert!(mistake("4", 0x1020).is_some());
}

/// A rule that applies to very few inputs is hardly tested, which is no pass.
#[test]
fn few_inputs_are_no_pass() {
    let riscv = (isa_riscv::machine(), isa_riscv::abi::ilp32());
    let riscv = TargetModel::derive(&riscv.0, &riscv.1).unwrap();
    let rule = |condition: &str, form: &str| {
        riscv.with(|model| {
            let text =
                format!("select rare\n (add $a #c)\n if {condition}\n {form} rd=$dst rs1=$a imm=c");
            let set = RuleSet::parse(model, &text).unwrap();
            both(model, &set.rules[0], RUNS, LIMIT).unwrap()
        })
    };
    // Random inputs try the numbers of a rule and those next to them.
    for condition in ["c == 50", "c == 1234", "c + 1 == 50"] {
        let tested = rule(condition, "ADDI").tested;
        assert!(tested.unwrap().only_near().is_some(), "{condition}");
    }
    let rare = rule("c - 20 == 30", "ADDI");
    let Err(Failure::NearlyAllSkipped(inputs)) = rare.tested else {
        panic!("{:?}", rare.tested);
    };
    assert!(
        inputs.passed > 0 && inputs.skipped() > 1000 * inputs.passed,
        "{inputs}"
    );
    // The few near its numbers were not enough, so the others did not stop early.
    assert!(inputs.skipped() > 2 * 1000 * RUNS, "{inputs}");
    assert_eq!(rare.proved, Ok(Answer::Proved));
    let rarer = rule("c - 1000 == 777", "ADDI");
    let Err(Failure::NeverApplied(inputs)) = rarer.tested else {
        panic!("{:?}", rarer.tested);
    };
    assert_eq!(inputs.passed, 0);
    assert_eq!(rarer.proved, Ok(Answer::Proved));
    // This one is still below the limit. It is the hand-written rule that skips the
    // most inputs.
    let text = include_str!("../../../tests/unproved-rules/arm7tdmi.rules");
    let set = RuleSet::parse(arm(), text).unwrap();
    let rarest = set
        .rules
        .iter()
        .find(|rule| rule.name == "add_too_high_first");
    let inputs = test(arm(), rarest.unwrap(), RUNS).unwrap();
    assert!(inputs.skipped() > 200 * inputs.passed, "{inputs}");
    // An example is an example, however rare the inputs are.
    let wrong = rule("c - 20 == 30", "XORI");
    assert!(matches!(wrong.tested, Err(Failure::Example(_))));
}

/// The state of a run adds and removes rules by their own text.
#[test]
fn splits_a_file_into_its_rules() {
    let toymin = toymin();
    toymin.with(|model| {
        let text = include_str!("../../../tests/unproved-rules/toymin.rules");
        let all = RuleSet::parse(model, text).unwrap().rules;
        let parts = RuleSet::split(model, text).unwrap();
        assert_eq!(parts.len(), all.len());
        for ((part, rule), expected) in parts.iter().zip(&all) {
            let alone = RuleSet::parse(model, part).unwrap().rules;
            let shown = [rule, expected, &alone[0]].map(|rule| format!("{rule:?}"));
            assert_eq!((alone.len(), &shown[0]), (1, &shown[2]));
            assert_eq!((&rule.name, &rule.name), (&expected.name, &alone[0].name));
            let ends = [
                part.starts_with(char::is_alphabetic),
                part.contains("\n\n;"),
            ];
            assert_eq!(ends, [true, false], "{part}");
        }
        // Nobody can read the first. The second writes no result.
        let add =
            |result: &str| format!("select x\n  (add $a $b)\n  ADD rd={result} ra=$a rb=$b\n");
        for wrong in [
            "select x\n  (add $a $b)",
            &add("$c"),
            &add("$dst").repeat(2),
        ] {
            let error = RuleSet::split(model, wrong).unwrap_err();
            assert!(matches!(error, NoList::Refused(_)), "{error:?}");
        }
        assert_eq!(RuleSet::split(model, "; nothing\n").unwrap().len(), 0);
    });
}

/// A rule can write what the meaning of an instruction shows for its operands, and the
/// addresses and names that it does not show are refused.
#[test]
fn shown_operands_can_be_written() {
    let mut targets = toy_isas::all();
    targets.extend([
        (isa_lanai::machine(), isa_lanai::abi::abi()),
        (isa_or1k::machine(), isa_or1k::abi::abi()),
        (isa_riscv::machine(), isa_riscv::abi::ilp32()),
    ]);
    let mut shown = 0;
    for (machine, abi) in &targets {
        shown += check_operands(&TargetModel::derive(machine, abi).unwrap());
    }
    // Only ARM has words near the code.
    let on_arm = check_operands(arm());
    assert!(shown > 100 && on_arm > 10, "{shown} {on_arm}");
}

/// Returns how many addresses are shown.
fn check_operands(model: &TargetModel) -> usize {
    let operators = model.abi.elf.relocations.iter().map(|r| match &r.operator {
        Some(operator) => format!("reloc(\"{operator}\", @s)"),
        None => "@s".into(),
    });
    let mut all: BTreeSet<_> = operators.collect();
    all.extend(["pool(c)", "pool(@s)", "reloc(\"other\", @s)"].map(String::from));
    let empty = RuleSet::parse(model, "").unwrap();
    let instructions = WorkList::new(model, &empty).unwrap().instructions;
    let is_usable = |name: &String| {
        let found = instructions.iter().find(|known| known.name == *name);
        found.is_none_or(|found| found.is_usable)
    };
    let forms = 0..model.syntax.forms.len();
    let texts = forms.map(|form| model::meaning::meaning(model, form).unwrap().operands);
    let texts: Vec<_> = texts.collect();
    let mut count = 0;
    for (form, resolved) in model.syntax.forms.iter().enumerate() {
        let name = &resolved.form.name;
        let kinds = resolved
            .operands
            .iter()
            .map(|operand| &operand.operand.kind);
        if !is_usable(name) {
            continue;
        }
        let is_refused = |operand, value: &str| refused(model, &texts, form, operand, value);
        for (index, (kind, text)) in kinds.zip(&texts[form]).enumerate() {
            if *kind == OperandKind::Register {
                continue;
            }
            if let OperandKind::Names(names) = kind {
                assert!(!text.contains('@'), "{name}: {text}");
                let shown = shown_names(text);
                // All of them would take minutes.
                for (written, value) in
                    [&shown[0], &shown[shown.len() / 2], &shown[shown.len() - 1]]
                {
                    let known = names
                        .iter()
                        .find(|(number, _)| i64::from(*number) == *value);
                    assert_eq!(
                        known.unwrap().1,
                        written.trim_matches('"'),
                        "{name}: {text}"
                    );
                    assert!(!is_refused(index, written), "{name}: {text}: {written}");
                }
                let is_shown =
                    |value: &u32| shown.iter().any(|(_, known)| *known == i64::from(*value));
                if let Some((_, other)) = names.iter().find(|(value, _)| !is_shown(value)) {
                    assert!(
                        is_refused(index, &format!("\"{other}\"")),
                        "{name}: {text}: {other}"
                    );
                }
                continue;
            }
            let (text, addresses) = text.split_once(", or ").unwrap_or((text, ""));
            if let Some((_, others)) = text.split_once(", except ") {
                for other in others.split(" and ") {
                    assert!(is_refused(index, other), "{name}: {text}: {other}");
                }
            }
            // The only comma inside of an address is before the symbol.
            let addresses = addresses.replace("\", @s", "\" @s");
            let addresses = addresses.split(", ").filter(|address| !address.is_empty());
            let addresses: BTreeSet<_> = addresses.map(|a| a.replace("\" @s", "\", @s")).collect();
            assert!(addresses.is_subset(&all), "{name}: {text}");
            count += addresses.len();
            for address in &all {
                let is_shown = addresses.contains(address);
                assert_eq!(
                    is_refused(index, address),
                    !is_shown,
                    "{name}: {text}: {address}"
                );
            }
        }
    }
    count
}

/// Whether a rule cannot use this value for an operand. All other errors come from the
/// rest of the rule. `texts` has the shown operands of each form.
fn refused(
    model: &TargetModel,
    texts: &[Vec<String>],
    form: usize,
    wanted: usize,
    address: &str,
) -> bool {
    let facts = &model.instructions[form];
    let is_jump = facts.transfer.is_some();
    // Other instructions first write the flags that this one reads.
    let changes = |form: usize, flag| {
        let implicit = &model.instructions[form].implicit;
        implicit
            .iter()
            .any(|(register, access)| *register == flag && access.write == Write::Always)
    };
    let reads_no_flag = |form: &usize| {
        let facts = &model.instructions[*form];
        facts.transfer.is_none() && !facts.implicit.iter().any(|(_, access)| access.read)
    };
    let implicit = facts.implicit.iter();
    let flags = implicit.filter(|(register, access)| access.read && register.width == 1);
    let before = flags.map(|(flag, _)| {
        let mut forms = (0..model.instructions.len()).filter(reads_no_flag);
        let writer = forms.find(|form| changes(*form, *flag)).unwrap();
        written(model, texts, writer, None)
    });
    // One can write several.
    let mut steps: Vec<_> = before.collect::<BTreeSet<_>>().into_iter().collect();
    // `@s` is a label there, and a word near the code has the address of a symbol.
    let address = if is_jump {
        address.replace("pool(@s)", "pool(@t)")
    } else {
        address.into()
    };
    steps.push(written(model, texts, form, Some((wanted, &address))));
    let inputs = (0..8).fold("#c".to_owned(), |sum, index| {
        format!("(add {sum} $in{index})")
    });
    let pattern = match is_jump {
        true => format!("(branch (eq {inputs} @t) @s)"),
        false => format!("(add {inputs} @s)"),
    };
    let text = format!("select address\n  {pattern}\n  {}", steps.join("\n  "));
    let error = RuleSet::parse(model, &text).err().unwrap_or_default();
    let is_refused = [
        "has no relocation",
        "is not the distance from the PC",
        "it must go to the label of the pattern",
        "the ISA does not allow it with these numbers",
    ];
    let is_refused = is_refused.iter().any(|reason| error.contains(reason));
    // These come after the check of the address.
    let changes = format!("`{}`: it changes", model.syntax.forms[form].form.name);
    let others = ["no instruction writes the result", &changes];
    let is_other = error.is_empty() || others.iter().any(|other| error.contains(other));
    assert!(is_refused || is_other, "{text}\n{error}");
    is_refused
}

/// An instruction with a value of its own for each operand, except for one.
fn written(
    model: &TargetModel,
    texts: &[Vec<String>],
    form: usize,
    special: Option<(usize, &str)>,
) -> String {
    let resolved = &model.syntax.forms[form];
    let facts = &model.instructions[form].operands;
    let transfer = model.instructions[form].transfer.as_ref();
    let label = transfer.and_then(|transfer| match transfer.target {
        Destination::Label(index) | Destination::Absolute(index) => Some(index),
        _ => None,
    });
    let mut text = resolved.form.name.clone();
    for (index, (operand, facts)) in resolved.operands.iter().zip(facts).enumerate() {
        let is_register = operand.operand.kind == OperandKind::Register;
        let kind = &operand.operand.kind;
        let value = match (special, facts.access.write) {
            (Some((wanted, value)), _) if index == wanted => value.into(),
            (_, Write::Never) if is_register => format!("$in{index}"),
            (_, _) if is_register && facts.access.needs_old_value() => {
                format!("$in{index} -> $out{form}_{index}")
            }
            _ if is_register => format!("$out{form}_{index}"),
            _ if label == Some(index) => "@s".into(),
            _ if let OperandKind::Names(_) = kind => shown_names(&texts[form][index])[0].0.clone(),
            _ => {
                let raw = 0..1u64 << operand.bits.len();
                let mut values = raw.filter_map(|raw| operand.decode(raw).ok());
                let shown = &texts[form][index];
                let others = shown
                    .split_once(", except ")
                    .map_or("", |(_, others)| others);
                let is_other =
                    |value: &i64| others.split([' ', ',']).any(|v| v == value.to_string());
                // -0 cannot be written.
                let value = values.find(|value| !is_other(value) && *value != NEGATIVE_ZERO);
                value.unwrap().to_string()
            }
        };
        text += &format!(" {}={value}", operand.operand.name);
    }
    text
}

/// Whether an entry and a rule have the same outermost operation.
#[test]
fn knows_the_entries_of_a_rule() {
    let toymin = toymin();
    toymin.with(|model| {
        let text = include_str!("../../../tests/unproved-rules/toymin.rules");
        let set = RuleSet::parse(model, text).unwrap();
        let list = WorkList::new(model, &set).unwrap();
        let entries = |name: &str| -> Vec<_> {
            let rule = set.rules.iter().find(|rule| rule.name == name).unwrap();
            let entries = list.entries.iter().filter(|entry| entry.is_for(rule));
            entries.map(|entry| &*entry.name).collect()
        };
        assert_eq!(entries("xor_constant"), ["`xor`"]);
        assert_eq!(entries("branch_eq"), ["a branch on `eq`"]);
        assert_eq!(entries("eq"), ["`eq`"]);
        assert_eq!(entries("copy")[..2], ["`copy`", "a copy of a register"]);
        let sums = entries("add");
        assert_eq!(sums.len(), 5, "{sums:?}");
        assert!(sums.contains(&"adding 8 to `r14`"), "{sums:?}");
        // Every rule is for at least one entry, so that somebody can submit it.
        for rule in &set.rules {
            assert!(!entries(&rule.name).is_empty(), "{}", rule.name);
        }
    });
}

/// The list shares values exactly like `shareValues` in Rules.cpp: only what is used
/// at least twice and is no constant. If that fails, no other rule is tried.
#[test]
fn shares_only_what_is_used_twice() {
    let and = "select and\n (and $a $b)\n AND_R rd=$dst rn=$a rm=$b";
    let not = "select not\n (xor $a -1)\n MVN_R rd=$dst rm=$a";
    let and_not = "select and_not\n (and (xor $a -1) $b)\n BIC_R rd=$dst rn=$b rm=$a";
    let sub = "select sub_too\n (sub $a $b)\n SUB_R rd=$dst rn=$a rm=$b";
    let once = "rewrite sub\n (sub $a $b)\n (and $a $b)";
    let twice = "rewrite sub\n (sub $a $b)\n (and $a $a)";
    let unused = "rewrite sub\n (sub $a $b)\n (and $b $b)";
    let constant = "rewrite sub\n (sub $a $b)\n (xor (xor $a $b) $b)";
    let ones = || Tree::constant(Number::Literal(-1)).unwrap();
    let inverted = |a| Tree::operation(Operation::Binary(Binary::Xor), [a, ones()]);
    let from_inverted = |[a, b]: [Tree; 2]| subtraction([inverted(a), b]);
    let minus_ones = |[a, _]: [Tree; 2]| subtraction([a, ones()]);
    let check =
        |what: &str, rules: &[&str], tree: &dyn Fn([Tree; 2]) -> Tree, free: &[usize], expected| {
            let compiles = compiles_late(arm(), rules, tree, Some(2), free);
            assert_eq!(compiles, expected, "{what}");
        };
    check("used once", &[once, and_not], &from_inverted, &[], true);
    check("not used", &[unused, and], &from_inverted, &[3, 4], true);
    check("a constant", &[constant, not], &minus_ones, &[3], true);
    check("no rule", &[twice, and], &from_inverted, &[3, 4], false);
    check(
        "no register",
        &[twice, and, not],
        &from_inverted,
        &[],
        false,
    );
    check(
        "one register",
        &[twice, and, not],
        &from_inverted,
        &[3],
        true,
    );
    check(
        "another rule",
        &[twice, sub, and],
        &from_inverted,
        &[3, 4],
        false,
    );
}

/// What the only rule in the text costs.
fn cost(model: &TargetModel, text: &str) -> Result<u32, String> {
    let rules = RuleSet::parse(model, text).unwrap();
    let [rule] = &rules.rules[..] else {
        panic!("{text} is not one rule");
    };
    rule.cost(model)
}

/// The numbers are calculated by hand from the table in docs/instruction-costs.md.
#[test]
fn costs_of_rules() {
    for (instructions, expected) in [
        ("ADD_R rd=$dst rn=$a rm=$b", 1),
        // A shift by a register.
        ("LSL_R rd=$dst rm=$a rs=$b", 2),
        ("MUL rd=$dst rm=$a rs=$b", 3),
        ("MOV_I rd=$t imm=1\nMLA rd=$dst rm=$a rs=$b rn=$t", 1 + 4),
        ("UMULL rdlo=$t rdhi=$dst rm=$a rs=$b", 4),
        (
            "LDR_I_PCREL rd=$t offset=pool(7)\nADD_R rd=$dst rn=$a rm=$t",
            3 + 1,
        ),
        // Nobody knows the condition, so the higher cost counts.
        (
            "CMP_R rn=$a rm=$b\nMUL_COND rd=$a -> $dst rm=$a rs=$b cond=eq",
            1 + 3,
        ),
    ] {
        let text = format!("select rule\n(sub $a $b)\n{instructions}");
        assert_eq!(cost(arm(), &text), Ok(expected), "{text}");
    }
    let branch = "select rule\n(branch (eq $a $b) @l)\nCMP_R rn=$a rm=$b\nBEQ target=@l";
    assert_eq!(cost(arm(), branch), Ok(1 + 3));
    let rewrite = "rewrite rule\n(sext8 $a)\n(shrs (shl $a 24) 24)";
    assert_eq!(cost(arm(), rewrite), Ok(0));
    // The number depends on the program, and this form allows neither 0 nor all ones.
    let rotated = "select rule\n(add $a #c)\nif c == 4\nADD_IR rd=$dst rn=$a imm=0xefd + c";
    assert_eq!(cost(arm(), rotated), Ok(1));
    // The toy ISAs have no processor.
    let toy = "select rule\n(value @s)\nLUI rd=$high imm=reloc(\"%hi\", @s)\n\
               ORI rd=$dst ra=$high imm=reloc(\"%lo\", @s)";
    toymin().with(|model| assert_eq!(cost(model, toy), Ok(2)));
    // This branch has a delay slot, which does not count.
    let branch = "select rule\n(branch (eq $a $b) @l)\nCMP ra=$a rb=$b\nBEQ target=@l";
    toyflags().with(|model| assert_eq!(cost(model, branch), Ok(2)));
    let all = include_str!("../../../tests/unproved-rules/arm7tdmi.rules");
    for rule in RuleSet::parse(arm(), all).unwrap().rules {
        assert!(
            rule.cost(arm()).is_ok(),
            "{}: {:?}",
            rule.name,
            rule.cost(arm())
        );
    }
}

#[test]
fn the_cost_of_a_factor_that_the_rule_calculates() {
    let multiply = "MUL rd=$dst rm=$a rs=$t";
    let condition = |name| {
        format!(
            "MOV_I rd=$s imm=1\nCMP_I rn=$s imm=1\nMOV_I_COND rd=$s -> $t imm=0x10000 cond={name}\n\
             MUL rd=$u rm=$a rs=$t\nADD_R rd=$dst rn=$u rm=$s"
        )
    };
    for (instructions, expected) in [
        (format!("MOV_I rd=$t imm=100\n{multiply}"), 1 + 2),
        // The other factor does not count.
        ("MOV_I rd=$t imm=100\nMUL rd=$dst rm=$t rs=$a".into(), 1 + 3),
        (format!("MOV_I rd=$t imm=0x10000\n{multiply}"), 1 + 4),
        (
            format!("MOV_I rd=$s imm=1\nLSL_I rd=$t rm=$s amount=24\n{multiply}"),
            1 + 1 + 5,
        ),
        (
            format!("LDR_I_PCREL rd=$t offset=pool(5)\n{multiply}"),
            3 + 2,
        ),
        (
            format!("LDR_I_PCREL rd=$t offset=pool(0x12345678)\n{multiply}"),
            3 + 5,
        ),
        // The first one counts ones at the start of the factor, the second does not.
        (
            "MVN_I rd=$t imm=0\nSMULL rdlo=$low rdhi=$dst rm=$a rs=$t".into(),
            1 + 3,
        ),
        (
            "MVN_I rd=$t imm=0\nUMULL rdlo=$low rdhi=$dst rm=$a rs=$t".into(),
            1 + 6,
        ),
        // It depends on `$a`, or on a condition.
        (
            format!("MOV_I rd=$s imm=1\nADD_R rd=$t rn=$s rm=$a\n{multiply}"),
            1 + 1 + 3,
        ),
        (
            format!(
                "MOV_I rd=$s imm=1\nCMP_I rn=$a imm=0\n\
                 MOV_I_COND rd=$s -> $t imm=0x10000 cond=eq\n{multiply}"
            ),
            1 + 1 + 1 + 3,
        ),
        // The compiler knows no constant of the program before it runs.
        (format!("MOV_I rd=$t imm=c\n{multiply}"), 1 + 3),
        (
            format!("LDR_I_PCREL rd=$t offset=pool(c)\n{multiply}"),
            3 + 3,
        ),
        // Here the rule decides the condition too.
        (condition("eq"), 1 + 1 + 1 + 4 + 1),
        (condition("ne"), 1 + 1 + 1 + 2 + 1),
    ] {
        let text = format!("select rule\n(mul $a #c)\n{instructions}");
        assert_eq!(cost(arm(), &text), Ok(expected), "{text}");
    }
}

/// The names of the rules in the order in which the compiler tries them.
fn order(model: &TargetModel, text: &str) -> Vec<String> {
    let rules = RuleSet::parse(model, text).unwrap();
    let order = rules.by_priority(model).unwrap().into_iter();
    order.map(|rule| rule.name.clone()).collect()
}

/// For each criterion, the first rule wins only because of it: the next criterion
/// says the opposite, and so does the order of the file. Here, everything that a rule needs
/// is in registers.
#[test]
fn each_criterion_goes_before_the_next_one() {
    let multiply = "MUL rd=$t rm=$a rs=$b\nADD_R rd=$dst rn=$t rm=$b";
    let long = "UMULL rdlo=$t rdhi=$dst rm=$a rs=$b";
    for (criterion, first, second) in [
        // 4 cycles and one more register, or 5 cycles.
        (
            "cycles",
            &*format!("select first\n(sub $a $b)\n{long}"),
            &*format!(
                "select second\n(sub $a $b)\n{}\nADD_R rd=$dst rn=$u rm=$b",
                multiply.replace("$dst", "$u")
            ),
        ),
        // The first one needs fewer cycles, but only the second one keeps `$a`.
        (
            "cycles before overwritten operands",
            "select first\n(sub $a $b)\nCMP_R rn=$a rm=$b\n\
             ADD_R_COND rd=$a -> $dst rn=$a rm=$b cond=eq",
            "select second\n(sub $a $b)\nCMP_R rn=$a rm=$b\nCMP_R rn=$a rm=$b\n\
             LSL_R rd=$dst rm=$a rs=$b",
        ),
        // Both need 4 cycles. One has an additional register, the other one none.
        (
            "overwritten operands",
            &format!("select first\n(sub $a $b)\n{long}"),
            &format!(
                "select second\n(sub $a $b)\n{}ADD_R_COND rd=$a -> $dst rn=$a rm=$b cond=eq",
                "CMP_R rn=$a rm=$b\n".repeat(3)
            ),
        ),
        // Both need 4 cycles. One has 8 bytes, the other one 4.
        (
            "additional registers",
            &format!("select first\n(sub $a $b)\n{multiply}"),
            &format!("select second\n(sub $a $b)\n{long}"),
        ),
        // Both need 3 cycles and no additional register. One has 8 bytes, the other
        // one 12.
        (
            "bytes",
            "select first\n(sub $a $b)\nCMP_R rn=$a rm=$b\nLSL_R rd=$dst rm=$a rs=$b",
            "select second\n(sub $a $b)\nADD_R rd=$t rn=$a rm=$b\nADD_R rd=$u rn=$t rm=$b\n\
             ADD_R rd=$dst rn=$u rm=$b",
        ),
        // Both need 4 cycles, no additional register, and 8 bytes of instructions.
        (
            "bytes with words near the code",
            &format!("select first\n(sub $a $b)\n{multiply}"),
            "select second\n(sub $a $b)\nLDR_I_PCREL rd=$t offset=pool(7)\n\
             ADD_R rd=$dst rn=$a rm=$t",
        ),
        (
            "flags",
            "select first\n(sub $a $b)\nSUB_R rd=$dst rn=$a rm=$b",
            "select second\n(sub $a $b)\nSUBS_R rd=$dst rn=$a rm=$b",
        ),
        (
            "operations, constants and symbols",
            "select first\n(add (add $a $b) $c)\nADD_R rd=$dst rn=$a rm=$b",
            "select second\n(add $a $a)\nADD_R rd=$dst rn=$a rm=$a",
        ),
        (
            "fixed values and registers",
            "select first\n(add $a $a)\nADD_R rd=$dst rn=$a rm=$a",
            "select second\n(add $a $b)\nADD_R rd=$dst rn=$a rm=$b",
        ),
    ] {
        let text = format!("{second}\n\n{first}");
        assert_eq!(order(arm(), &text), ["first", "second"], "{criterion}");
    }
    // Nothing else is different.
    let [one, other] = ["one", "other"]
        .map(|name| format!("select {name}\n(sub $a $b)\nSUB_R rd=$dst rn=$a rm=$b"));
    let both = |a, b| order(arm(), &format!("{a}\n\n{b}"));
    assert_eq!(both(&one, &other), ["one", "other"]);
    assert_eq!(both(&other, &one), ["other", "one"]);
}

/// How many registers the only rule in the text needs besides its operands and its
/// result.
fn additional(model: &TargetModel, text: &str) -> usize {
    let rules = RuleSet::parse(model, text).unwrap();
    let [rule] = &rules.rules[..] else {
        panic!("{text} is not one rule");
    };
    let registers = Registers::new(model, rule).unwrap();
    registers.additional(model, rule).unwrap()
}

#[test]
fn additional_registers_are_those_at_the_same_time() {
    for (instructions, expected) in [
        ("dst=a+b", 0),
        // Each value takes the place of the one before, whatever its name is.
        ("t=a+a; u=t+t; dst=u+b", 0),
        // Two values, and then three, at the same time.
        ("t=a+a; u=b+b; dst=t+u", 1),
        ("t=a+a; u=b+b; v=a+a; w=t+u; dst=w+v", 2),
        // Never more than two of the five.
        ("t=a+a; u=b+b; v=t+u; w=a+a; x=w+w; dst=v+x", 1),
        // The result is there already when `$t` is written.
        ("UMULL rdlo=$t rdhi=$dst rm=$a rs=$b", 1),
        // `rd` must not be `rm`, and LLVM keeps it apart from `rs` too.
        ("t=a+a; MUL rd=$dst rm=$t rs=$b", 1),
        ("t=a+a; MUL rd=$dst rm=$b rs=$t", 1),
        ("t=a+a; u=b+b; v=t+b; MUL rd=$dst rm=$v rs=$u", 2),
        // Without a result in between, the pattern's operands are apart anyway.
        ("MUL rd=$dst rm=$a rs=$b", 0),
        // A value that nobody needs any more is free again after the multiplication.
        ("t=a+a; MUL rd=$u rm=$b rs=$t; dst=u+b", 1),
        // `MLA` only reads three operands, and the third one counts too.
        ("t=a+a; MLA rd=$dst rm=$a rs=$b rn=$t", 1),
        // An early result can share the register of an operand that is copied to the other
        // result.
        (
            "t=a+a; UMLAL rdlo=$t -> $low rdhi=$a -> $dst rm=$a rs=$b",
            1,
        ),
        // In a pseudo-instruction, LLVM reserves one for each value, except if the
        // result replaces it in the same operand.
        ("t=a+a; CMP_R rn=$t rm=$b; ADC_R rd=$dst rn=$t rm=$b", 1),
        (
            "t=a+a; u=t+t; CMP_R rn=$u rm=$b; ADC_R rd=$dst rn=$u rm=$b",
            2,
        ),
        // The old value is in the register of the result before `$t` is read.
        (
            "t=a+a; u=b+b; CMP_R rn=$a rm=$b; ADD_R_COND rd=$u -> $dst rn=$t rm=$b cond=eq",
            1,
        ),
        (
            "t=a+a; CMP_R rn=$a rm=$b; ADD_R_COND rd=$a -> $dst rn=$t rm=$b cond=eq",
            1,
        ),
        (
            "t=a+a; CMP_R rn=$a rm=$b; ADD_R_COND rd=$t -> $dst rn=$a rm=$b cond=eq",
            0,
        ),
        // Flags do not count.
        ("SUBS_R rd=$dst rn=$a rm=$b", 0),
    ] {
        let mut text = String::from("select rule\n(sub $a $b)");
        for instruction in instructions.split("; ") {
            text += "\n";
            // `t=a+b` is short for an addition of registers.
            text += &match instruction.split(['=', '+']).collect::<Vec<_>>()[..] {
                [sum, a, b] if !instruction.contains(' ') => {
                    format!("ADD_R rd=${sum} rn=${a} rm=${b}")
                }
                _ => instruction.into(),
            };
        }
        assert_eq!(additional(arm(), &text), expected, "{text}");
    }
    // Without a result, or with one in a fixed register that does not count.
    let store = "select rule\n(store32 $a $b)\nMOV_R rd=$t rm=$a\nSTR_I rd=$t rn=$b offset=0";
    assert_eq!(additional(arm(), store), 1);
    let copy = |into| {
        format!("select rule\n(copy $a) -> {into}\nMOV_R rd=$t rm=$a\nMOV_R rd={into} rm=$t")
    };
    // LLVM gives a value the return address's register, and never the stack pointer.
    assert_eq!(additional(arm(), &copy("lr")), 0);
    assert_eq!(additional(arm(), &copy("sp")), 1);
    // `SETLR` overwrites a register that it does not name. That counts, but only
    // once, and also if a value needs no additional register.
    for (instructions, expected) in [
        ("SETLR rs=$a\nMOV rd=$dst rs=$a", 1),
        ("SETLR rs=$a\nSETLR rs=$a\nMOVLR rd=$dst", 1),
        ("MOV rd=$t rs=$a\nSETLR rs=$t\nMOV rd=$dst rs=$t", 1),
        // Without `SETLR`. `$a` is copied to the register of the result before `$t` is
        // read, so `$t` cannot be there.
        ("MOV rd=$t rs=$a\nSUB rd=$a -> $dst rs=$t", 1),
        ("MOV rd=$t rs=$a\nSUB rd=$t -> $dst rs=$a", 0),
        (
            "MOV rd=$t rs=$a\nMOV rd=$u rs=$a\nSETLR rs=$t\nADD rd=$u -> $dst rs=$t",
            2,
        ),
    ] {
        let text = format!("select rule\n(copy $a)\n{instructions}");
        let target = toyshort_with_implicit_r3();
        target.with(|model| assert_eq!(additional(model, &text), expected, "{text}"));
    }
    // Nothing is overwritten.
    let riscv = (isa_riscv::machine(), isa_riscv::abi::ilp32());
    let zero = "select rule\n(copy $a)\nADD rd=x0 rs1=$a rs2=$a\nADD rd=$dst rs1=$a rs2=x0";
    riscv.with(|model| assert_eq!(additional(model, zero), 0));
}

/// How many values from before the rule the only rule in the text replaces.
fn overwritten(model: &TargetModel, text: &str) -> usize {
    let rules = RuleSet::parse(model, text).unwrap();
    let [rule] = &rules.rules[..] else {
        panic!("{text} is not one rule");
    };
    let overwritten = rule.overwritten(model);
    // The search leaves out candidates by this one, so it must not be worse.
    let decoder = model.machine.isa.decode_index();
    let least = rule.least_priority(model).unwrap();
    assert!(least <= rule.priority(model, &decoder).unwrap(), "{text}");
    assert_eq!(least.cost.overwritten as usize, overwritten, "{text}");
    overwritten
}

#[test]
fn each_operand_that_a_rule_overwrites_counts_once() {
    let short = |pattern: &str, instructions: &str| {
        let text = format!("select rule\n{pattern}\n{instructions}");
        common::toyshort().with(|model| overwritten(model, &text))
    };
    let sum = "(add $a $b)";
    for (pattern, instructions, expected) in [
        (sum, "ADD rd=$a -> $dst rs=$b", 1),
        // In the middle, also if the rule reads the operand again.
        (sum, "ADD rd=$a -> $t rs=$b\nSUB rd=$t -> $dst rs=$b", 1),
        (sum, "ADD rd=$a -> $t rs=$b\nSUB rd=$t -> $dst rs=$a", 1),
        // The same one twice, and two.
        (
            sum,
            "ADD rd=$a -> $t rs=$b\nADD rd=$a -> $u rs=$b\nADD rd=$t -> $dst rs=$u",
            1,
        ),
        (
            sum,
            "ADD rd=$a -> $t rs=$b\nADD rd=$b -> $u rs=$t\nADD rd=$t -> $dst rs=$u",
            2,
        ),
        // Both operands of the pattern are the same one.
        ("(add $a $a)", "ADD rd=$a -> $dst rs=$a", 1),
        // Values that the rule has made, also from a constant.
        (sum, "MOV rd=$t rs=$a\nADD rd=$t -> $dst rs=$b", 0),
        (
            "(add $a #c)",
            "MOVI rd=$t imm=c & 255\nADD rd=$t -> $dst rs=$a",
            0,
        ),
        // The result is in another register, so the copy is always there.
        ("(add $a $b) -> r1", "ADD rd=$a -> r1 rs=$b", 1),
        // Nothing is copied.
        ("(add r1 $a) -> r1", "ADD rd=r1 -> r1 rs=$a", 0),
    ] {
        let found = short(pattern, instructions);
        assert_eq!(found, expected, "{pattern}\n{instructions}");
    }

    let compare = "CMP_R rn=$a rm=$b\n";
    for (instructions, expected) in [
        ("ADD_R_COND rd=$a -> $dst rn=$a rm=$b cond=eq", 1),
        // LLVM does not know that the operand is replaced, because the rule still needs it.
        // So it always reserves a register for the copy.
        (
            "ADD_R_COND rd=$a -> $t rn=$a rm=$b cond=eq\nADD_R rd=$dst rn=$t rm=$a",
            1,
        ),
        // The value of a fixed register from before the rule is always copied.
        ("ADD_R_COND rd=sp -> $dst rn=$a rm=$b cond=eq", 1),
    ] {
        let text = format!("select rule\n(sub $a $b)\n{compare}{instructions}");
        assert_eq!(overwritten(arm(), &text), expected, "{text}");
    }
    // An instruction has written the register without an operand for it.
    let text = "select rule\n(add $a $b)\nSETLR rs=$a\nADD rd=r3 -> $dst rs=$b";
    let target = toyshort_with_implicit_r3();
    target.with(|model| assert_eq!(overwritten(model, text), 0));
}

/// Each word near the code counts 4, whatever it holds.
#[test]
fn the_size_has_the_words_near_the_code() {
    for (instructions, expected) in [
        ("ADD_R rd=$dst rn=$a rm=$b", 4),
        ("LDR_I_PCREL rd=$dst offset=pool(@s)", 8),
        (
            "LDR_I_PCREL rd=$t offset=pool(7)\nLDR_I_PCREL rd=$u offset=pool(7)\n\
             ADD_R rd=$dst rn=$t rm=$u",
            20,
        ),
    ] {
        let pattern = match instructions.contains("@s") {
            true => "(value @s)",
            false => "(sub $a $b)",
        };
        let text = format!("select rule\n{pattern}\n{instructions}");
        let rules = RuleSet::parse(arm(), &text).unwrap();
        assert_eq!(rules.rules[0].bytes_with_words(arm()), expected, "{text}");
    }
}

/// Each number is added to the same one of the other cost, and compares before the next one.
/// The next one always says the opposite.
#[test]
fn costs_of_whole_expressions_compare_field_by_field() {
    let cost = |[cycles, overwritten, registers, bytes, flags]: [u32; 5]| Cost {
        cycles,
        overwritten,
        registers,
        bytes,
        flags,
    };
    assert_eq!(
        cost([1, 20, 300, 4000, 50000]).checked_add(cost([5, 60, 700, 8000, 90000])),
        Some(cost([6, 80, 1000, 12000, 140000]))
    );
    let way = |[covered, fixed]: [usize; 2], own, others| {
        let rule = RuleCost {
            covered: Reverse(covered),
            fixed: Reverse(fixed),
            cost: cost(own),
        };
        rule.with(cost(others))
    };
    for (what, first, second) in [
        // The rule alone costs more, and covers less.
        (
            "cycles",
            way([1, 0], [2, 1, 1, 0, 0], [0; 5]),
            way([2, 0], [1, 0, 0, 0, 0], [2, 0, 0, 0, 0]),
        ),
        (
            "overwritten",
            way([1, 0], [1, 1, 1, 4, 0], [1, 0, 1, 4, 0]),
            way([1, 0], [2, 1, 0, 4, 0], [0, 1, 0, 0, 0]),
        ),
        (
            "registers",
            way([1, 0], [1, 0, 1, 4, 0], [1, 0, 0, 4, 0]),
            way([1, 0], [2, 0, 1, 4, 0], [0, 0, 1, 0, 0]),
        ),
        (
            "bytes",
            way([1, 0], [1, 0, 0, 4, 1], [0, 0, 0, 0, 1]),
            way([1, 0], [1, 0, 0, 4, 0], [0, 0, 0, 4, 0]),
        ),
        (
            "flags",
            way([1, 0], [1, 0, 0, 4, 1], [0; 5]),
            way([2, 0], [1, 0, 0, 4, 1], [0, 0, 0, 0, 1]),
        ),
        (
            "covered",
            way([2, 0], [1, 0, 0, 4, 1], [0; 5]),
            way([1, 1], [1, 0, 0, 4, 0], [0, 0, 0, 0, 1]),
        ),
        (
            "fixed",
            way([2, 1], [1, 0, 0, 4, 1], [0; 5]),
            way([2, 0], [1, 0, 0, 4, 1], [0; 5]),
        ),
    ] {
        assert!(first < second, "{what}");
    }
}

/// Each value that takes the place of the one before could be in several registers.
/// Trying all of these ways would take years.
#[test]
fn many_values_take_no_time() {
    let mut text = String::from("select rule\n(sub $a $b)\nADD_R rd=$t0 rn=$a rm=$a\n");
    for index in 1..30 {
        let old = index - 1;
        text += &format!("ADD_R rd=$t{index} rn=$t{old} rm=$t{old}\n");
    }
    // Then five at the same time.
    for index in 0..5 {
        text += &format!("ADD_R rd=$u{index} rn=$a rm=$t29\n");
    }
    text += "ADD_R rd=$v0 rn=$u4 rm=$u0\nADD_R rd=$v1 rn=$v0 rm=$u1\n\
             ADD_R rd=$v2 rn=$v1 rm=$u2\nADD_R rd=$dst rn=$v2 rm=$u3";
    assert_eq!(additional(arm(), &text), 4, "{text}");
}

/// If an instruction replaces two values, the first result can be in the register
/// of the second old value. The cost must not depend on that random choice, which
/// more instructions in front change.
#[test]
fn the_cost_when_two_results_cross() {
    for others in 0..40 {
        let other = |index| format!("MOV_I rd=$other{index} imm=0\n");
        let others_first: String = (0..others).map(other).collect();
        // The upper half is large, and the lower one small.
        let text = format!(
            "select rule\n(mul $a $b)\n{others_first}MOV_I rd=$one imm=1\nMOV_I rd=$x imm=1\n\
             MOV_I rd=$y imm=0x1000000\nUMLAL rdlo=$x -> $low rdhi=$y -> $high rm=$one rs=$one\n"
        );
        for (factor, expected) in [("low", 1 + 1), ("high", 1 + 4)] {
            let text = format!("{text}MUL rd=$dst rm=$a rs=${factor}");
            let expected = others + 3 + 4 + expected;
            assert_eq!(cost(arm(), &text), Ok(expected), "{text}");
        }
    }
}
