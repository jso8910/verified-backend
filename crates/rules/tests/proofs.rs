//! What only the prover can find: mistakes for a few inputs among billions, for
//! registers that LLVM chooses later, and in a model of the target.
mod common;

use std::time::{Duration, Instant};

use isa_abi::{
    elf::{Range, Relocation},
    registers::Preservation,
};
use isa_spec::{
    evaluator::evaluate,
    instruction_semantics::{
        Effect, Expr, OperandRef, Register, RegisterValue, add, and_expr, bool_const, constant,
        equal, extract, fixed_register, not_expr, read_fixed_register, read_memory,
        read_register_field, register_field, select, sub, xor_expr,
    },
    isa_specification::field_in,
    machine::Machine,
    semantic_matching::MachineState,
};
use model::{Base, TargetModel};
use prover::{Answer, Method, NEVER, contradiction, decide, prove, solve, solve_with};
use rand::{SeedableRng, rngs::StdRng};
use rules::{
    Action, Place, RESULT, Rule, RuleSet,
    operation::{OPERATIONS, Operation},
    registers::Registers,
    stack_pointer::{self, StackPointer},
    test::{
        About, Failure, INSERTED_AS_ONE, INSERTED_SEPARATELY, Inputs, Notice, Part, test,
        test_within,
    },
};

use common::{
    LIMIT, RUNS, Target, fails, instruction, is_refused_by_tester, passes, solve_with_then,
    toyflags, toymin, toyshort,
};

/// The prover's answer about one rule.
#[track_caller]
fn answer(target: impl Target, text: &str) -> Result<Answer, String> {
    target.with(|model| answer_in(model, text))
}

#[track_caller]
fn answer_in(model: &TargetModel, text: &str) -> Result<Answer, String> {
    let set = RuleSet::parse(model, text).expect(text);
    let [rule] = &set.rules[..] else {
        panic!("one rule at a time: {text}");
    };
    prove(model, rule, LIMIT)
}

/// The value that a write of a test ISA always has.
#[track_caller]
fn known(value: &RegisterValue) -> Expr {
    value.known().expect("the manual says it").clone()
}

/// Whether random inputs alone show that this rule is wrong.
fn refused_by_tester((machine, abi): &common::Toy, text: &str) -> Result<(), String> {
    let model = TargetModel::derive(machine, abi).expect("the toys are supported");
    let set = RuleSet::parse(&model, text).expect(text);
    is_refused_by_tester(&model, &set.rules[0], RUNS)
}

/// The counterexample must contain all of these texts.
#[track_caller]
fn is_wrong(answer: Result<Answer, String>, reasons: &[&str]) {
    let Ok(Answer::Wrong(example)) = &answer else {
        panic!("{answer:?} should be wrong");
    };
    for reason in reasons {
        assert!(example.contains(reason), "{example} has no {reason}");
    }
}

fn number_of(field: &str) -> Expr {
    Expr::Operand(OperandRef::ImmediateField(field.into()))
}

/// `add` that gives something else if both operands are in the same register.
fn that_compares_numbers(target: common::Toy, [a, b]: [&str; 2]) -> common::Toy {
    let (mut machine, abi) = target;
    let sum = add(read_register_field(a, 32), read_register_field(b, 32));
    let same = equal(number_of(a), number_of(b));
    let result = select(same, constant(0, 32), sum);
    instruction(&mut machine, "add").effects =
        vec![Effect::write_register(register_field("rd"), result)];
    (machine, abi)
}

fn toymin_that_compares_numbers() -> common::Toy {
    that_compares_numbers(toymin(), ["ra", "rb"])
}

/// LLVM can put two equal values in one register, or a value and its copy.
#[test]
fn shared_registers() {
    fails(
        toymin_that_compares_numbers(),
        "select wrong\n (add $a $b)\n ADD rd=$dst ra=$a rb=$b",
        "gives 0x0 instead of",
    );
    // The result can only be in the register of `$b` if `$a` is there too.
    fails(
        that_compares_numbers(toyshort(), ["rd", "rs"]),
        "select wrong\n (add $a $b)\n ADD rd=$a -> $dst rs=$b",
        "gives 0x0 instead of",
    );
    // LLVM can read the stack pointer in place of `$t`, which is a copy of it.
    let (mut machine, abi) = toymin();
    let sum = add(read_register_field("ra", 32), read_register_field("rb", 32));
    let sp = machine.isa.sp.register; // r14
    let is_sp = equal(number_of("ra"), constant(sp.identifier.into(), 4));
    let effect = Effect::write_register(register_field("rd"), select(is_sp, constant(0, 32), sum));
    instruction(&mut machine, "add").effects = vec![effect];
    is_wrong(
        answer(
            (machine, abi),
            "select wrong\n (add $a $b)\n MOV rd=$t ra=$a\n ADD rd=$dst ra=$t rb=$b",
        ),
        &["gives 0x0 instead of", "$t in r14"],
    );
    // With one register for each value, `$t` and `$a` always differ here, because
    // `$a` is read after `$t` is written.
    let double = "select wrong\n (shl $a 1)\n MOV rd=$t ra=$a\n ADD rd=$dst ra=$t rb=$a";
    is_wrong(
        answer(toymin_that_compares_numbers(), double),
        &["gives 0x0 instead of"],
    );
    passes(toymin(), double);
}

/// LLVM looks at each operand by itself. So a value that an instruction reads twice can
/// be in two registers, which hold the same.
#[test]
fn one_value_in_two_registers() {
    let [a, b] = ["ra", "rb"].map(|field| read_register_field(field, 32));
    let same = equal(number_of("ra"), number_of("rb"));
    let with = |value: Expr| {
        let (mut machine, abi) = toymin();
        instruction(&mut machine, "add").effects =
            vec![Effect::write_register(register_field("rd"), value)];
        (machine, abi)
    };
    let sum = add(a.clone(), b.clone());
    let only_same = || with(select(same.clone(), sum.clone(), constant(0, 32)));
    let one_step = "select one_step\n (shl $a 1)\n ADD rd=$dst ra=$a rb=$a";
    let two_steps = "select two_steps\n (shl (xor $a 1) 1)\n XORI rd=$t ra=$a imm=1\n \
                     ADD rd=$dst ra=$t rb=$t";
    // Q180. Random inputs alone show it too.
    let mut missed = vec![];
    let mut try_tester =
        |toy: common::Toy, text| missed.extend(refused_by_tester(&toy, text).err());
    try_tester(only_same(), one_step);
    try_tester(only_same(), two_steps);
    is_wrong(
        answer(only_same(), one_step),
        &["gives 0x0 instead of", "(`ra`), $a in", "(`rb`)"],
    );
    is_wrong(
        answer(only_same(), two_steps),
        &[
            "gives 0x0 instead of",
            INSERTED_SEPARATELY,
            "(`ra`), $t in",
            "(`rb`)",
        ],
    );
    // A register that the rule names itself stays that one. If a target allows LLVM to
    // replace operands, which ours do not, only those from a virtual register can get the
    // mark `renamable` that this needs. Generated C++ never sets it.
    passes(
        only_same(),
        "select one_step\n (shl sp 1)\n ADD rd=$dst ra=sp rb=sp\n
         select allocated\n (shl r6 1)\n ADD rd=$dst ra=r6 rb=r6\n
         select two_steps\n (shl r5 1)\n ADD rd=$t ra=r5 rb=r5\n ORI rd=$dst ra=$t imm=0",
    );
    // This compares the registers too, but it does the same for equal values.
    let harmless = with(select(same.clone(), add(a.clone(), a.clone()), sum.clone()));
    passes(harmless, &[one_step, two_steps].join("\n"));

    // One of the operands is read and written. Both of the others are still free.
    let old = read_register_field("rd", 32);
    let with_old = |same: Expr| with(select(same, add(old.clone(), sum.clone()), old.clone()));
    let tied = "select tied\n (add (shl $a 1) $a)\n ADD rd=$a -> $dst ra=$a rb=$a";
    try_tester(with_old(same.clone()), tied);
    is_wrong(
        answer(with_old(same.clone()), tied),
        &["(`ra`), $a in", "(`rb`), $dst in"],
    );
    passes(with_old(bool_const(true)), tied);

    // Each operand can be in every register that it can name, also if the other one
    // cannot name it.
    let is_high = equal(extract(number_of("ra"), 3, 3), constant(1, 1));
    let narrow = |value: Expr| {
        let (mut machine, abi) = with(value);
        instruction(&mut machine, "add").forms[0].when = field_in("rb", ["1xxx"]);
        (machine, abi)
    };
    let only_high = narrow(select(is_high, sum.clone(), constant(0, 32)));
    try_tester(only_high.clone(), one_step);
    is_wrong(answer(only_high, one_step), &["gives 0x0 instead of"]);
    passes(narrow(sum), one_step);
    assert!(missed.is_empty(), "{missed:#?}");
}

/// The compiler copies `sp` to `r5` before the instruction. `$b` can be there too if it
/// has the same value, although the pattern names no fixed register.
#[test]
fn values_beside_a_copy_to_a_fixed_register() {
    let [a, b, old] = ["ra", "rb", "rd"].map(|field| read_register_field(field, 32));
    let same = equal(number_of("rd"), number_of("rb"));
    let toy = |if_same: Expr| {
        let (mut machine, abi) = toymin();
        let value = select(same.clone(), if_same, sub(a.clone(), b.clone()));
        instruction(&mut machine, "xor").effects =
            vec![Effect::write_register(register_field("rd"), value)];
        (machine, abi)
    };
    let rule = "select difference\n (sub $a $b) -> r5\n XOR rd=sp -> r5 ra=$a rb=$b";
    is_wrong(answer(toy(old.clone()), rule), &["$b in r5"]);
    passes(toy(sub(a.clone(), old.clone())), rule);
    let into_r6 = rule.replace("r5", "r6");
    is_wrong(answer(toy(old.clone()), &into_r6), &["$b in r6"]);
    // With one register for each value, `$b` is never in that of the result.
    let into_dst = rule.replace("-> r5\n", "\n").replace("-> r5", "-> $dst");
    is_wrong(answer(toy(old), &into_dst), &["$b in"]);
}

/// `rd = rd - ra`, but `rd` stays as it is if `ra` and `rb` are the same register.
fn toymin_that_may_keep_a_register() -> common::Toy {
    let (mut machine, abi) = toymin();
    let [a, b, old] = ["ra", "rb", "rd"].map(|field| read_register_field(field, 32));
    let same = equal(number_of("ra"), number_of("rb"));
    let taken = select(same, sub(b, a.clone()), a);
    instruction(&mut machine, "add").effects = vec![Effect::write_register(
        register_field("rd"),
        sub(old, taken),
    )];
    (machine, abi)
}

/// LLVM can put `$t` and its copy `$b` into one register, also if the result
/// replaces a register that the pattern reads. The old value of that is no longer
/// needed then, so nothing may follow from it.
#[test]
fn old_values_that_are_replaced() {
    for (from, to) in [("$a", "$dst"), ("$a", "r5"), ("r5", "r6"), ("r5", "r5")] {
        let into = match to {
            "$dst" => String::new(),
            register => format!(" -> {register}"),
        };
        let rule = format!(
            "select wrong\n (sub (sub {from} $b) $b){into}\n SUB rd=$u ra={from} rb=$b\n \
             ORI rd=$t ra=$b imm=0\n ADD rd=$u -> {to} ra=$t rb=$b"
        );
        let answer = answer(toymin_that_may_keep_a_register(), &rule);
        is_wrong(answer, &["instruction 3 with $b in"]);
    }
}

/// `$t` is in the register of the result before the last instruction, which is no
/// contradiction to the old value there.
#[test]
fn old_values_that_the_result_replaces() {
    for register in ["sp", "lr"] {
        passes(
            (isa_arm::machine(), isa_arm::abi::aapcs32()),
            &format!(
                "select down\n (add {register} #c) -> {register}\n if c <= -8 && c >= -200\n \
                 CMP_R rn={register} rm={register}\n \
                 SUB_I_COND rd={register} -> $t rn={register} imm=8 cond=eq\n \
                 SUB_I_COND rd=$t -> {register} rn=$t imm=-8 - c cond=eq"
            ),
        );
    }
}

/// An instruction that puts a new value in `r5` cannot also read the old one. The
/// prover took both as equal, and proved the first two rules, where they differ.
#[test]
fn registers_that_need_two_values() {
    let pattern = "select wrong\n (and (divu 1 (or (xor r5 $a) (eq $a 0))) 0) -> r5\n \
                   ORI rd=$t ra=$a imm=0\n";
    let old = "`ADD`: `rd` replaces the value of `r5`, which `ra` reads. Copy the old value in an \
               instruction before, as in `$old`, and read `$old` instead of `r5`";
    let toy = toymin_that_may_keep_a_register;
    fails(
        toy(),
        &format!("{pattern} ADD rd=$t -> r5 ra=r5 rb=$a"),
        old,
    );
    let copied = format!("{pattern} ORI rd=$u ra=$a imm=0\n ADD rd=$t -> r5 ra=r5 rb=$u");
    fails(toy(), &copied, old);
    fails(
        toy(),
        "select wrong\n (sub $a r5) -> r5\n ADD rd=$a -> r5 ra=r5 rb=$a",
        old,
    );

    // The way out. The instruction also changes its register in place if all of
    // them are the same value. These use XOR, which the solver decides fast.
    let all_bits = |implicit: Option<Register>| {
        let (mut machine, abi) = toymin();
        let [a, b, old] = ["ra", "rb", "rd"].map(|field| read_register_field(field, 32));
        let old = match implicit {
            Some(register) => xor_expr(old, read_fixed_register(register, 4, 32)),
            None => old,
        };
        let result = Effect::write_register(register_field("rd"), xor_expr(xor_expr(old, a), b));
        instruction(&mut machine, "add").effects = vec![result];
        (machine, abi)
    };
    fails(
        all_bits(None),
        "select wrong\n (xor (xor $a r5) $b) -> r5\n ADD rd=$a -> r5 ra=r5 rb=$b",
        old,
    );
    passes(
        all_bits(None),
        "select copied
          (xor (xor $a r5) $b) -> r5
          ORI rd=$old ra=r5 imm=0
          ADD rd=$a -> r5 ra=$old rb=$b

        select same
          (xor (xor r5 r5) $b) -> r5
          ADD rd=r5 -> r5 ra=r5 rb=$b",
    );

    // If the instruction reads the register by itself, only its result can move.
    let by_itself = || all_bits(Some(Register(5)));
    let reason = "`ADD`: `rd` replaces the value of `r5`, which the instruction needs without an \
                  operand for it. \
                  Write a new value instead, as in `rd=$a -> $new`, and copy `$new` to `r5` in an \
                  instruction after it";
    let pattern = "(xor (xor (xor $a r5) $b) $c) -> r5";
    fails(
        by_itself(),
        &format!("select wrong\n {pattern}\n ADD rd=$a -> r5 ra=$b rb=$c"),
        reason,
    );
    passes(
        by_itself(),
        &format!(
            "select copied
              {pattern}
              ADD rd=$a -> $new ra=$b rb=$c
              ORI rd=r5 ra=$new imm=0

            select elsewhere
              (xor (xor (xor $a r5) $b) $c)
              ADD rd=$a -> $dst ra=$b rb=$c

            select same
              (xor (xor (xor r5 r5) $b) $c) -> r5
              ADD rd=r5 -> r5 ra=$b rb=$c"
        ),
    );
}

/// Before an instruction, r5 can hold `$b` although the rule reads r5 there or later.
/// Each rule is wrong only if it does, with another value than the old one of r5.
#[test]
fn registers_that_are_free() {
    let [a, b, old] = ["ra", "rb", "rd"].map(|field| read_register_field(field, 32));
    // r15 is the return address, which LLVM can use for values after saving it.
    // `add` has another result if `ra` names the register, and `xor` never.
    let toy = |register: u128, named: Expr, otherwise: Expr| {
        let (mut machine, abi) = toymin();
        let write = |value| vec![Effect::write_register(register_field("rd"), value)];
        let is_named = equal(number_of("ra"), constant(register, 4));
        instruction(&mut machine, "add").effects = write(select(is_named, named, otherwise));
        let difference = sub(sub(old.clone(), a.clone()), b.clone());
        instruction(&mut machine, "xor").effects = write(difference);
        (machine, abi)
    };
    let mut proved = vec![];
    let mut missed = vec![];
    let mut try_rule = |toy: common::Toy, name: &str, rule: &str| {
        let text = format!("select wrong\n {rule}");
        missed.extend(refused_by_tester(&toy, &text).err());
        let answer = answer(toy, &text);
        match &answer {
            Ok(Answer::Wrong(example)) => assert!(example.contains(name), "{example}"),
            Ok(Answer::Proved) => proved.push(rule.to_owned()),
            _ => panic!("{rule}: {answer:?}"),
        }
    };
    for (name, register) in [("r5", 5), ("r15", 15)] {
        let negated = sub(constant(0, 32), b.clone());
        let taken = sub(old.clone(), add(a.clone(), b.clone()));
        for rule in [
            // LLVM copies the old value to another register, just before.
            "(sub r5 (add $b $b))\n ADD rd=r5 -> $dst ra=$b rb=$b",
            "(sub (sub r5 (add $b $b)) $b)\n ADD rd=r5 -> $u ra=$b rb=$b\n \
             SUB rd=$dst ra=$u rb=$b",
            // The last instruction needs only a copy too, which LLVM can move up.
            "(sub (sub r5 (sub r5 (add $b $b))) $b)\n ORI rd=$z ra=r5 imm=0\n \
             ADD rd=$z -> $u ra=$b rb=$b\n XOR rd=r5 -> $dst ra=$u rb=$b",
            // LLVM can move the second ORI before the ADD.
            "(sub (sub r5 (add $b $b)) r5)\n ORI rd=$z ra=r5 imm=0\n \
             ADD rd=$z -> $u ra=$b rb=$b\n ORI rd=$v ra=r5 imm=0\n SUB rd=$dst ra=$u rb=$v",
            // LLVM can move the ADD before the second SUB, which writes r5.
            "(sub (sub r5 $a) (sub (sub r5 $a) (add $b $b))) -> r5\n SUB rd=$z ra=r5 rb=$a\n \
             SUB rd=r5 ra=r5 rb=$a\n ADD rd=$z -> $u ra=$b rb=$b\n SUB rd=r5 ra=r5 rb=$u",
        ] {
            let toy = toy(register, negated.clone(), taken.clone());
            let rule = rule.replace("r5", name);
            // The last one changes the register twice, and reads the first value.
            if name == "r15" && rule.contains("-> r15\n") {
                let model = TargetModel::derive(&toy.0, &toy.1).unwrap();
                let refusal = RuleSet::parse(&model, &format!("select wrong\n {rule}"));
                let refusal = refusal
                    .err()
                    .expect("it uses the return address in between");
                assert!(
                    refusal.contains("`r15` has the return address"),
                    "{refusal}"
                );
                continue;
            }
            try_rule(toy, &format!("$b in {name}"), &rule);
        }
    }
    // No instruction needs r5. If both were equal, the pattern would not be defined.
    let toy = toy(5, constant(0, 32), add(a.clone(), b.clone()));
    let rule = "(add (add $a (and (divu 1 (xor r5 $a)) 0)) $b)\n ADD rd=$dst ra=$a rb=$b";
    try_rule(toy, "$a in r5", rule);
    assert!(proved.is_empty(), "wrong rules are proved: {proved:#?}");
    assert!(missed.is_empty(), "{missed:#?}");
}

/// The first ADD is wrong if `$b` is in r5. After it, r5 has the value again that the
/// rule means. Without that, the evaluator would find these counterexamples right.
#[test]
fn counterexamples_with_fixed_registers() {
    let [a, b, old] = ["ra", "rb", "rd"].map(|field| read_register_field(field, 32));
    let toy = |xor: Effect| {
        let (mut machine, abi) = toymin();
        let is_r5 = equal(number_of("ra"), constant(5, 4));
        let taken = sub(old.clone(), add(a.clone(), b.clone()));
        let sum = select(is_r5, sub(constant(0, 32), b.clone()), taken);
        instruction(&mut machine, "add").effects =
            vec![Effect::write_register(register_field("rd"), sum)];
        instruction(&mut machine, "xor").effects = vec![xor];
        (machine, abi)
    };
    let same = || sub(a.clone(), b.clone());
    // The last instruction reads r5 by itself.
    let r5 = read_fixed_register(Register(5), 4, 32);
    let reads = Effect::write_register(register_field("rd"), add(sub(r5, old.clone()), same()));
    is_wrong(
        answer(
            toy(reads),
            "select wrong\n (add (add $b $b) (and r5 0))\n ORI rd=$z ra=r5 imm=0\n \
             ADD rd=$z -> $u ra=$b rb=$b\n XOR rd=$u -> $dst ra=$b rb=$b",
        ),
        &["$b in r5"],
    );
    // It writes r5 by itself.
    let sum = add(old.clone(), add(a.clone(), b.clone()));
    let writes = Effect::write_register(fixed_register(Register(5), 4), sum);
    is_wrong(
        answer(
            toy(writes),
            "select wrong\n (add r5 (and $b 0)) -> r5\n ORI rd=$z ra=r5 imm=0\n \
             ADD rd=$z -> $u ra=$b rb=$b\n XOR rd=$u ra=$b rb=$b",
        ),
        &["$b in r5"],
    );
}

/// If the instruction reads the register itself, another operand there has the same
/// value.
#[test]
fn registers_that_an_instruction_reads() {
    let (mut machine, abi) = toymin();
    let [a, b] = ["ra", "rb"].map(|field| read_register_field(field, 32));
    let same = equal(number_of("ra"), number_of("rb"));
    let value = select(same, add(a.clone(), a.clone()), add(a, b));
    let r5 = read_fixed_register(Register(5), 4, 32);
    let is_r5 = equal(number_of("ra"), constant(5, 4));
    let by_itself = select(is_r5, read_register_field("ra", 32), r5);
    let mut implicit = machine.clone();
    instruction(&mut machine, "add").effects =
        vec![Effect::write_register(register_field("rd"), value)];
    passes(
        (machine, abi),
        "select one_step\n (add r5 $b)\n ADD rd=$dst ra=r5 rb=$b\n
         select two_steps\n (sub (add r5 $b) $b)\n ADD rd=$t ra=r5 rb=$b\n SUB rd=$dst ra=$t rb=$b",
    );
    let sum = add(read_register_field("rb", 32), by_itself);
    instruction(&mut implicit, "add").effects =
        vec![Effect::write_register(register_field("rd"), sum)];
    passes(
        (implicit, toymin().1),
        "select one_step\n (add r5 $b)\n ADD rd=$dst ra=$b rb=$b\n
         select two_steps\n (sub (add r5 $b) $b)\n ADD rd=$t ra=$b rb=$b\n SUB rd=$dst ra=$t rb=$b",
    );

    // The instruction leaves r5 as it is, or not. So it needs the old value.
    let (mut machine, abi) = toymin();
    let [a, b] = ["ra", "rb"].map(|field| read_register_field(field, 32));
    let is_0 = equal(b, constant(0, 32));
    instruction(&mut machine, "add").effects = vec![
        Effect::write_register(register_field("rd"), a.clone()),
        Effect::write_register_if(is_0, fixed_register(Register(5), 4), a),
    ];
    passes(
        (machine, abi),
        "select one_step\n (select (eq $b 0) $a r5) -> r5\n ADD rd=$t ra=$a rb=$b\n
         select two_steps\n (select (eq $b 0) $a r5) -> r5\n ORI rd=$c ra=$b imm=0\n \
         ADD rd=$t ra=$a rb=$c",
    );
}

/// An operand and a register that the instruction uses by itself can be the same one in
/// new registers for each instruction, unless the instruction writes both.
#[test]
fn registers_beside_implicit_ones() {
    let [a, b] = ["ra", "rb"].map(|field| read_register_field(field, 32));
    let r5 = || fixed_register(Register(5), 4);
    let is_r5 = |field: &str| equal(number_of(field), constant(5, 4));
    let zero = || constant(0, 32);
    let write_rd = |value: Expr| Effect::write_register(register_field("rd"), value);
    let toy = |effects: Vec<Effect>| {
        let (mut machine, abi) = toymin();
        instruction(&mut machine, "add").effects = effects;
        (machine, abi)
    };

    // A result can be in a register that the instruction only reads. LLVM can move the
    // ORI before the ADD, and then `$t` can be in r5.
    let sum = add(
        sub(a.clone(), b.clone()),
        read_fixed_register(Register(5), 4, 32),
    );
    let reads = |if_r5: Expr| toy(vec![write_rd(select(is_r5("rd"), if_r5, sum.clone()))]);
    let rule = "select result\n (sub (add (sub $a $b) r5) r5)\n ADD rd=$t ra=$a rb=$b\n \
                ORI rd=$v ra=r5 imm=0\n SUB rd=$dst ra=$t rb=$v";
    is_wrong(
        answer(reads(zero()), rule),
        &["instruction 1 with", "$t in r5"],
    );
    passes(reads(sum.clone()), rule);
    // Only the second proof of the rule finds this, and a step in between does not hide it.
    for value in ["$dst", "(sub $a $b)"] {
        let answer = |target: common::Toy| {
            target.with(|model| {
                let rule = &RuleSet::parse(model, rule).unwrap().rules[0];
                solve_with_then(model, rule, About::Rule, value)
            })
        };
        is_wrong(answer(reads(zero())), &["instruction 1 with", "$t in r5"]);
        assert_eq!(answer(reads(sum.clone())), Ok(Answer::Proved), "{value}");
    }

    // An operand that is read can be in a register that the instruction writes. LLVM
    // can copy `$a` there for the ADD, and keep it in another register too.
    let sum = add(a.clone(), b.clone());
    let writes = |if_r5: Expr| {
        let value = select(is_r5("ra"), if_r5, sum.clone());
        toy(vec![
            write_rd(a.clone()),
            Effect::write_register(r5(), value),
        ])
    };
    let rule = "select operand\n (sub (add $a $b) $a) -> r5\n ADD rd=$t ra=$a rb=$b\n \
                SUB rd=r5 ra=r5 rb=$a";
    is_wrong(
        answer(writes(zero()), rule),
        &["instruction 1 with $a in r5"],
    );
    passes(writes(sum.clone()), rule);
    // Two results of an instruction are never in one register, also if it always writes
    // both.
    passes(
        writes(sum.clone()),
        "select sum\n (add $a $b) -> r5\n ADD rd=$t ra=$a rb=$b",
    );
    // A result that replaces an operand is not in a register that the instruction still
    // reads.
    let (mut machine, abi) = toymin();
    let taken = add(a.clone(), read_fixed_register(Register(5), 4, 32));
    let difference = sub(read_register_field("rd", 32), taken);
    instruction(&mut machine, "xori").effects = vec![write_rd(difference)];
    passes(
        (machine, abi),
        "select replaced\n (sub $a (add $b r5))\n XORI rd=$a -> $dst ra=$b imm=0",
    );
    // The rule itself puts both into one.
    is_wrong(
        answer(
            writes(sum.clone()),
            "select twice\n (add $a $b) -> r5\n ADD rd=r5 ra=$a rb=$b",
        ),
        &["written twice"],
    );
}

/// `r5` is the result, and LLVM allocates it to nothing else, so it has no value that the
/// compiler gives to a rule. The prover must still follow what an instruction leaves there
/// without an operand for it.
#[test]
fn results_that_an_instruction_writes_by_itself() {
    let [a, b] = ["ra", "rb"].map(|field| read_register_field(field, 32));
    let toy = |name: &str, value: Expr| {
        let (mut machine, mut abi) = toymin();
        let mut roles = abi.registers.roles.iter_mut();
        let role = roles.find(|role| role.name == "r5").unwrap();
        role.preservation = Preservation::Reserved;
        let r5 = fixed_register(Register(5), 4);
        instruction(&mut machine, name).effects = vec![
            Effect::write_register(register_field("rd"), a.clone()),
            Effect::write_register(r5, value),
        ];
        (machine, abi)
    };
    passes(
        toy("add", add(a.clone(), b.clone())),
        "select sum\n (add $a $b) -> r5\n ADD rd=$t ra=$a rb=$b",
    );
    // The XOR also writes the right value to `r5`, unless its operands are in one register.
    // Both have the value of `$a`, so that can happen. With one register for each value,
    // it never does.
    let same = equal(number_of("ra"), number_of("rb"));
    let sum = add(a.clone(), b.clone());
    let rule = "select wrong\n (shl $a 1) -> r5\n ADD rd=r5 ra=$a rb=$a\n MOV rd=$t ra=$a\n \
                XOR rd=$u ra=$t rb=$a";
    is_wrong(
        answer(toy("xor", select(same, constant(0, 32), sum.clone())), rule),
        &["gives 0x0 instead of"],
    );
    passes(toy("xor", sum), rule);
}

/// A result can be in the stack pointer although LLVM does not allocate it. This `add`
/// goes wrong only there, and only if the two copies of `$a` are in different registers.
#[test]
fn a_result_in_the_stack_pointer() {
    let toy = |is_wrong_there: bool| {
        let (mut machine, abi) = toymin();
        let sp = machine.isa.sp.register;
        let is_sp = equal(number_of("rd"), constant(sp.identifier.into(), 4));
        let differ = not_expr(equal(number_of("ra"), number_of("rb")));
        let sum = add(read_register_field("ra", 32), read_register_field("rb", 32));
        let there = match is_wrong_there {
            true => constant(0, 32),
            false => sum.clone(),
        };
        let value = select(and_expr(is_sp, differ), there, sum);
        instruction(&mut machine, "add").effects =
            vec![Effect::write_register(register_field("rd"), value)];
        (machine, abi)
    };
    let rule = "select double\n (shl $a 1)\n ADD rd=$dst ra=$a rb=$a";
    is_wrong(
        answer(toy(true), rule),
        &["gives 0x0 instead of", "$dst in r14"],
    );
    passes(toy(false), rule);
}

/// Inputs near a rule's numbers get new registers for each instruction too. No others
/// meet this condition, and the rule is right while each value has one register.
#[test]
fn new_registers_near_the_numbers_of_a_rule() {
    let [a, b] = ["ra", "rb"].map(|field| read_register_field(field, 32));
    let same = equal(number_of("ra"), number_of("rb"));
    let (mut machine, abi) = toymin();
    let value = select(same, add(a, b), constant(0, 32));
    instruction(&mut machine, "add").effects =
        vec![Effect::write_register(register_field("rd"), value)];
    let rule = "select doubled\n (shl (xor $a #c) 1)\n if c == 0x1234\n \
                XORI rd=$t ra=$a imm=c\n ADD rd=$dst ra=$t rb=$t";
    refused_by_tester(&(machine, abi), rule).unwrap();
}

/// Both tests of a rule with numbers get time, also if neither is ever finished. If one
/// ends early, the other one uses the rest.
#[test]
fn both_tests_share_the_time() {
    let limit = Duration::from_millis(500);
    let late = |condition: &str| {
        toymin().with(|model| {
            let text =
                format!("select add\n (add $a #c)\n if {condition}\n ADDI rd=$dst ra=$a imm=c");
            let set = RuleSet::parse(model, &text).unwrap();
            let start = Instant::now();
            let tested = test_within(model, &set.rules[0], About::Rule, usize::MAX >> 20, limit);
            assert!(start.elapsed() >= limit, "{condition}");
            let Err(Failure::Timeout(inputs)) = tested else {
                panic!("{tested:?}");
            };
            let late = inputs.notices.into_iter().map(|notice| match notice {
                Notice::NotFinished { part, passed, .. } => {
                    assert!(passed > 0, "{condition}: {part:?}");
                    part
                }
                notice => panic!("{notice}"),
            });
            Vec::from_iter(late)
        })
    };
    assert_eq!(late("c >= 0"), [Part::NearItsNumbers, Part::Others]);
    // The others stop after 5,000, so the first test goes on after them.
    assert_eq!(late("c == 0x1235"), [Part::NearItsNumbers]);
}

/// A rule that only inputs near its own numbers have tested gets a notice, whether it is
/// wrong elsewhere or not. A mistake near the numbers is a mistake.
#[test]
fn passed_only_near_its_own_numbers() {
    let tested = |condition: &str, form: &str, imm: &str| {
        toymin().with(|model| {
            let text = format!(
                "select it\n (add $a #c)\n if {condition}\n {form} rd=$dst ra=$a imm={imm}"
            );
            let set = RuleSet::parse(model, &text).unwrap();
            test(model, &set.rules[0], RUNS)
        })
    };
    for (condition, imm) in [
        ("c == 0x1235", "c"),
        ("c & 0xffff == 0x1234", "0x1234"),
        ("zext(c, 20) == 77", "77"),
    ] {
        let inputs = tested(condition, "ADDI", imm).unwrap();
        let [
            notice @ Notice::OnlyNearItsNumbers {
                near,
                others,
                skipped,
            },
        ] = &inputs.notices[..]
        else {
            panic!("{condition}: {:?}", inputs.notices);
        };
        assert_eq!((*near, near + others), (RUNS, inputs.passed), "{condition}");
        assert!(*skipped >= 5000 && skipped > &(others * 1000), "{notice}");
        assert_eq!(inputs.only_near(), Some(notice));
    }
    // Few other inputs passed, so there were not more of them.
    let few = tested("c & 0x1ff == 0x134", "ADDI", "c").unwrap();
    let [
        Notice::OnlyNearItsNumbers {
            others, skipped, ..
        },
    ] = few.notices[..]
    else {
        panic!("{:?}", few.notices);
    };
    assert!((1..5).contains(&others) && skipped == 5000, "{few:?}");
    let usual = tested("c >= 0", "ADDI", "c").unwrap();
    assert_eq!((usual.passed, usual.notices), (2 * RUNS, vec![]));
    let wrong = tested("c == 0x1235", "XORI", "c");
    assert!(matches!(wrong, Err(Failure::Example(_))), "{wrong:?}");
}

/// A copy to a register that is always 0 is lost, so the instruction reads 0 there.
#[test]
fn a_copy_to_a_register_that_is_always_0() {
    let (mut machine, abi) = (toy_isas::toymixed::machine(), toy_isas::toymixed::abi());
    let sum = add(
        read_register_field("rd", 32),
        read_register_field("rs1", 32),
    );
    let writes = Effect::write_register(fixed_register(Register(5), 5), sum);
    instruction(&mut machine, "cmovz").effects.push(writes);
    let rule =
        |pattern: &str| format!("select it\n {pattern} -> r5\n CMOVZ rd=$a -> r0 rs1=$b rs2=$b");
    let toy = (machine, abi);
    passes(toy.clone(), &rule("(add $b (and $a 0))"));
    // It is wrong in both ways.
    let tested = toy.clone().with(|model| {
        let set = RuleSet::parse(model, &rule("(add $a $b)")).unwrap();
        test(model, &set.rules[0], RUNS)
    });
    assert!(matches!(tested, Err(Failure::Example(_))), "{tested:?}");
    is_wrong(answer(toy, &rule("(add $a $b)")), &["$a = "]);
}

/// Each of these is wrong for a single constant.
#[test]
fn constants() {
    let cases = [
        (
            "(and $a #c)\n if c >= 0 && c <= 0x10000",
            "ANDI rd=$dst ra=$a imm=zext(c, 16)",
            "#c = 0x10000",
        ),
        (
            "(add $a #c)",
            "ADDI rd=$dst ra=$a imm=c + (c == -7)",
            "#c = 0xfffffff9",
        ),
        // 0x8000 is negative for `addi`.
        (
            "(add $a #c)\n if c >= 0 && c <= 0x8000",
            "ADDI rd=$dst ra=$a imm=sext(c, 16)",
            "#c = 0x8000",
        ),
    ];
    for (pattern, steps, constant) in cases {
        let rule = format!("select wrong\n {pattern}\n {steps}");
        is_wrong(answer(toymin(), &rule), &["instead of", constant]);
    }
}

/// `%hi` and `%lo` only fit together if both know how `%lo` is extended.
#[test]
fn addresses_of_symbols() {
    let riscv = || (isa_riscv::machine(), isa_riscv::abi::ilp32());
    let rule = |low: &str| {
        format!(
            "select symbol\n (value @s)\n LUI rd=$h imm=reloc(\"%hi\", @s)\n \
             {low} rd=$dst rs1=$h imm=reloc(\"%lo\", @s)"
        )
    };
    passes(riscv(), &rule("ADDI"));
    fails(riscv(), &rule("ORI"), "@s = 0x");
    // The other symbol.
    fails(
        toymin(),
        "select wrong\n (sub @s @t)\n LUI rd=$h imm=reloc(\"%hi\", @s)\n \
         ORI rd=$dst ra=$h imm=reloc(\"%lo\", @t)",
        "instead of",
    );
    // The linker takes an unsigned number too, if the signed one is out of range.
    let (machine, mut abi) = toymin();
    for relocation in &mut abi.elf.relocations {
        if relocation.operator.as_deref() == Some("%hi") {
            relocation.range = Range::Unsigned(32);
        }
    }
    is_wrong(
        answer(
            (machine, abi),
            "select wrong\n (ltu (value @s) 0x80000000)\n LUI rd=$t imm=reloc(\"%hi\", @s)\n \
             ANDI rd=$u ra=$t imm=0\n ORI rd=$dst ra=$u imm=1",
        ),
        &["gives 0x1 instead of 0x0", "@s = 0x8"],
    );
    // It also writes a high half of 0, which the assembler would refuse here.
    is_wrong(
        answer(
            lanai(),
            "select wrong\n (ltu (value @s) 0x10000)\n \
             OR_RI_HI rs1=r0 imm=reloc(\"hi\", @s) rd=$t\n SLI imm=0 rd=$dst",
        ),
        &["gives 0x0 instead of 0x1"],
    );
}

/// The program chooses its symbols, so a rule has to work for each address that one can have.
/// The target of a branch only has to be where the linker accepts it.
#[test]
fn every_address_of_a_symbol_must_fit() {
    let text = |place: &str| format!("the linker does not accept every address of {place}");
    let refused = |target, rule: &str, place: &str| {
        is_wrong(
            answer(target, rule),
            &[&text(place), "every 32-bit address"],
        );
    };
    let (first, second) = ("`@s` in instruction 1", "`@s` in instruction 2");
    // These reach the lowest 2 MB. Both sides give the same wherever a program links.
    refused(
        lanai(),
        "select symbol\n (value @s)\n SLI imm=@s rd=$dst",
        first,
    );
    refused(
        lanai(),
        "select sum\n (add $a (value @s))\n SLI imm=@s rd=$t\n ADD_R rs1=$a rs2=$t rd=$dst",
        first,
    );
    passes(
        lanai(),
        "select symbol\n (value @s)\n OR_RI_HI rs1=r0 imm=reloc(\"hi\", @s) rd=$t\n \
         OR_RI_LO rs1=$t imm=reloc(\"lo\", @s) rd=$dst",
    );
    // The condition of a rule says nothing about the address.
    refused(
        lanai(),
        "select symbol\n (add (value @s) #c)\n if c == 0\n SLI imm=@s rd=$dst",
        first,
    );

    let rule = "select symbol\n (value @s)\n LUI rd=$h imm=reloc(\"%hi\", @s)\n \
                ORI rd=$dst ra=$h imm=reloc(\"%lo\", @s)";
    let with = |operator: &str, range, alignment| {
        let (machine, mut abi) = toymin();
        for relocation in &mut abi.elf.relocations {
            if relocation.operator.as_deref() == Some(operator) {
                relocation.range = range;
                relocation.alignment = alignment;
            }
        }
        (machine, abi)
    };
    for range in [
        Range::Wrapping,
        Range::Signed(32),
        Range::Unsigned(32),
        Range::SignedOrUnsigned(32),
    ] {
        passes(with("%hi", range, 1), rule);
    }
    for (operator, place) in [("%hi", first), ("%lo", second)] {
        // Only one bit is missing, or only odd addresses are.
        for (range, alignment) in [
            (Range::Unsigned(31), 1),
            (Range::Signed(31), 1),
            (Range::SignedOrUnsigned(30), 1),
            (Range::Wrapping, 2),
        ] {
            refused(with(operator, range, alignment), rule, place);
        }
    }

    // A label only fits near its branch, and that is enough. The symbol that is compared
    // must always fit.
    let branch = "select branch\n (branch (eq $a (value @s)) @l)\n \
                  LUI rd=$h imm=reloc(\"%hi\", @s)\n ORI rd=$t ra=$h imm=reloc(\"%lo\", @s)\n \
                  BEQ ra=$a rb=$t target=@l";
    passes(toymin(), branch);
    refused(with("%lo", Range::Unsigned(31), 1), branch, second);
}

/// A pattern can have a symbol and a label, and the answer must not depend on
/// their names.
#[test]
fn branches_with_a_symbol() {
    let rule = |symbol: &str, label: &str, target: &str| {
        format!(
            "select branch\n (branch (eq $a (value @{symbol})) @{label})\n \
             LUI rd=$high imm=reloc(\"%hi\", @{symbol})\n \
             ADDI rd=$t rs1=$high imm=reloc(\"%lo\", @{symbol})\n \
             BEQ rs1=$a rs2=$t target=@{target}"
        )
    };
    let riscv = || (isa_riscv::machine(), isa_riscv::abi::ilp32());
    for (symbol, label) in [("s", "l"), ("a", "b"), ("b", "a")] {
        passes(riscv(), &rule(symbol, label, label));
        fails(
            riscv(),
            &rule(symbol, label, symbol),
            "the label of the pattern",
        );
    }
    // One name for both would say that both are the same address. Then this rule
    // could rely on an aligned symbol.
    let rule = "select wrong\n (branch (eq (and (value @l) 1) 1) @l)\n \
                XORI rd=$t rs1=zero imm=1\n BEQ rs1=$t rs2=zero target=@l";
    fails(riscv(), rule, "the pattern has `l` twice");
}

/// Adds a constant to the stack pointer in two steps.
fn steps(condition: &str, first: i32) -> String {
    format!(
        "select steps\n (add sp #c) -> sp\n if {condition}\n ADDI rd=sp ra=sp imm={first}\n \
         ADDI rd=sp ra=sp imm=c - {first}"
    )
}

/// Its calls push the return address, 4 bytes. The stack pointer is aligned to 8.
fn lanai() -> common::Toy {
    let abi = isa_lanai::abi::abi();
    let pushed = abi.registers.return_address.pushed_bytes();
    assert_eq!((pushed, abi.stack_alignment), (4, 8));
    (isa_lanai::machine(), abi)
}

/// An interrupt can come between two instructions. If the stack pointer is too high
/// then, it overwrites data that is still in use.
#[test]
fn steps_of_the_stack_pointer() {
    let small = "c >= -100 && c <= 100";
    passes(toymin(), &steps("c <= -40 && c >= -100", -40));
    passes(toymin(), &steps("c >= 40 && c <= 100", 40));
    // Too high, too low, the wrong way, and not aligned.
    for (condition, first) in [
        ("c >= 40 && c <= 100", 104),
        ("c <= -40 && c >= -100", -104),
        (small, 40),
        (small, -40),
        ("c <= -40 && c >= -100", 4),
        ("c >= 40 && c <= 100", -4),
        ("c <= -40 && c >= -100", -38),
        ("c >= 40 && c <= 100", 38),
    ] {
        fails(toymin(), &steps(condition, first), "in unsafe steps");
    }
    // Too low for only one value.
    let rare = "select steps\n (add sp #c) -> sp\n if c <= -40 && c >= -30000\n \
                ADDI rd=sp ra=sp imm=-40 - 8000 * (c == -7776)\n \
                ADDI rd=sp ra=sp imm=c + 40 + 8000 * (c == -7776)";
    is_wrong(
        answer(toymin(), rare),
        &["in unsafe steps", "#c = 0xffffe1a0"],
    );
    passes(
        toymin(),
        "select once\n (add sp #c) -> sp\n ADDI rd=$t ra=sp imm=100\n \
         ADDI rd=sp ra=$t imm=c - 100",
    );

    // The first of these writes the stack pointer without an operand for it.
    let implicit = "select implicit\n (add sp #c) -> sp\n if c <= 100\n \
                    XORI rd=$t ra=sp imm=0\n ADDI rd=sp ra=$t imm=c";
    passes(toymin(), implicit);
    let (mut machine, abi) = toymin();
    let sp = machine.isa.sp.register;
    let (number, width) = (sp.identifier.into(), sp.identifier_width.into());
    let above = add(
        read_fixed_register(Register(number), width, 32),
        constant(104, 32),
    );
    let effect = Effect::write_register(fixed_register(Register(number), width), above);
    instruction(&mut machine, "xori").effects.push(effect);
    fails((machine, abi), implicit, "in unsafe steps");
}

/// The definition of a safe step, compared with whole numbers.
#[test]
fn safe_steps() {
    let distances = [-1024, -16, -8, -4, -2, 0, 2, 4, 8, 16, 1024].map(|n: i64| 2 * n);
    let odd = [-12, -4, -1, 1, 4, 12, 1028];
    let far = [(1 << 31) - 8, 8 - (1 << 31)];
    let distances = [&distances[..], &odd, &far].concat();
    let limits = [0, 0x100, 1 << 31, (1 << 31) - 0x100, (1 << 32) - 0x100];
    for ((machine, abi), pushed) in [(toymin(), 0), (lanai(), 4)] {
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let is_safe = |first: i64, distances: &[i64]| {
            let values = [&[0], distances].concat().into_iter();
            let values = values.map(|d| constant(((first + d) as u32).into(), 32));
            let safe = stack_pointer::is_safe(&model, &values.collect::<Vec<_>>());
            let value = evaluate(&safe, &MachineState::default()).unwrap();
            value.value == 1
        };
        let is_aligned = |value: i64| value % 8 == 0;
        let is_after_push = |value: i64| !is_aligned(value) && is_aligned(value + pushed);
        let is_end = |value| is_aligned(value) || is_after_push(value);
        let mut safe = 0;
        // Nothing is known if the first or the last value is neither.
        let mut unknown = 0;
        for first in limits
            .iter()
            .flat_map(|limit| [limit + 0, limit + 1, limit + 4])
        {
            for last in distances.iter().copied() {
                assert!(is_safe(first, &[last]));
                let is_known = is_end(first) && is_end(first + last);
                let may_be_after_push = is_after_push(first) || is_after_push(first + last);
                for step in distances.iter().copied() {
                    let value = first + step;
                    let end = first + last;
                    let is_kept =
                        |from, to| from == to || !(is_after_push(from) && is_after_push(to));
                    let is_right = (0.min(last)..=0.max(last)).contains(&step)
                        && (is_aligned(value) || may_be_after_push && is_after_push(value))
                        && (is_after_push(first) && is_after_push(end)
                            || is_kept(first, value) && is_kept(value, end));
                    let expected = !is_known || is_right;
                    assert_eq!(
                        is_safe(first, &[step, last]),
                        expected,
                        "{first:#x} {step} {last}, {pushed} pushed"
                    );
                    // It does not matter which step is wrong.
                    assert_eq!(is_safe(first, &[0, step, last, last]), expected);
                    safe += usize::from(is_known && is_right);
                    unknown += usize::from(!is_known);
                }
            }
        }
        assert!(safe > 100 && unknown > 100, "{safe} {unknown}");
    }
}

/// If a call pushes the return address, the stack pointer is not aligned at the start
/// and at the end of a function. Only then, a step may be like that, too.
#[test]
fn steps_after_a_push() {
    // Moves by about 40 to 1000 bytes, with this rest after a division by 8.
    let steps = |is_down: bool, rest: i32, first: i32| {
        let (low, high) = (40 + rest, 1000 + rest);
        let range = match is_down {
            true => format!("c <= -{low} && c >= -{high}"),
            false => format!("c >= {low} && c <= {high}"),
        };
        // It goes back if the first step is too large.
        let second = match is_down != (first.abs() > high) {
            true => format!("SUB_RI_LO rd=sp rs1=sp imm={first} - c"),
            false => format!("ADD_RI_LO rd=sp rs1=sp imm=c - {first}"),
        };
        let name = if first < 0 { "SUB_RI_LO" } else { "ADD_RI_LO" };
        let first = first.abs();
        format!(
            "select steps\n (add sp #c) -> sp\n if {range} && (c & 7) == {rest}\n \
             {name} rd=sp rs1=sp imm={first}\n {second}"
        )
    };
    let unsafe_steps = |rule: &str| fails(lanai(), rule, "in unsafe steps");
    for (is_down, sign) in [(true, -1), (false, 1)] {
        // Between an aligned address and one that is not because of a push. The rule
        // cannot know which of the two is the first one.
        // From an aligned value to an unaligned one, and then to another one.
        for first in [4, 12, 36] {
            unsafe_steps(&steps(is_down, 4, sign * first));
        }
        // From an unaligned value to another one, and then to an aligned one.
        for first in [8, 40] {
            unsafe_steps(&steps(is_down, 4, sign * first));
        }
        // Not aligned at all, too far, and the wrong way.
        for first in [2, 42, 1008, -4, -8] {
            unsafe_steps(&steps(is_down, 4, sign * first));
        }
        // From one aligned address to another. A step must be aligned too.
        for first in [8, 40] {
            passes(lanai(), &steps(is_down, 0, sign * first));
        }
        for first in [4, 12, 36] {
            unsafe_steps(&steps(is_down, 0, sign * first));
        }
    }
    // From an unaligned start, two steps of 8 also end at an unaligned value. Then the
    // whole distance is wrong, not a step, so the rule stays. It is right from an
    // aligned start, and no rule can know which one it has.
    for (total, name) in [(16, "ADD_RI_LO"), (-16, "SUB_RI_LO")] {
        let step = format!("{name} rd=sp rs1=sp imm=8");
        let rule = format!("select steps\n (add sp {total}) -> sp\n {step}\n {step}");
        passes(lanai(), &rule);
    }
}

/// The question about the stack pointer is only asked with the result there. If the
/// random tester chose other registers too, it would hardly ever find a wrong step.
#[test]
fn the_question_puts_the_result_in_the_stack_pointer() {
    let (machine, abi) = toymin();
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let text = "select add\n (add $a #c)\n ADDI rd=$dst ra=$a imm=c";
    let sizes = |about, name: &str| size_of_class(&model, text, about, name);
    assert_eq!(sizes(About::StackPointer, RESULT), (1, true));
    let (all, can_be_there) = sizes(About::Rule, RESULT);
    assert!(all > 1 && can_be_there);
    // The other values stay where they can be.
    assert_eq!(sizes(About::StackPointer, "a"), sizes(About::Rule, "a"));

    // Also one that is copied to the result, if nothing else in the rule is there.
    let (machine, abi) = (isa_arm::machine(), isa_arm::abi::aapcs32());
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let text = "select add\n (add $a $b)\n CMP_R rn=$a rm=$a\n \
                ADD_R_COND rd=$a -> $dst rn=$a rm=$b cond=eq";
    let sizes = |about, name: &str| size_of_class(&model, text, about, name);
    assert_eq!(sizes(About::StackPointer, RESULT), (1, true));
    assert_eq!(sizes(About::StackPointer, "a"), sizes(About::Rule, "a"));
}

/// How many registers a value can be in, and whether the stack pointer is one of them.
fn size_of_class(model: &TargetModel, rule: &str, about: About, name: &str) -> (usize, bool) {
    let rule = &RuleSet::parse(model, rule).unwrap().rules[0];
    let registers = about.registers(model, rule).unwrap();
    let mut classes = registers.classes();
    let (_, class) = classes.find(|(known, _)| *known == name).unwrap();
    (
        class.len(),
        class.contains(&model.abi.registers.stack_pointer),
    )
}

/// With `$dst` in the stack pointer, `$a` must be there too, because the instruction also
/// reads the stack pointer. The random tester must not leave that to chance.
#[test]
fn the_result_decides_where_another_value_is() {
    let (machine, abi) = (isa_arm::machine(), isa_arm::abi::aapcs32());
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let decision = |text: &str| {
        let rule = &RuleSet::parse(&model, text).unwrap().rules[0];
        let decision = decide(&model, rule, None, LIMIT).unwrap();
        assert_eq!(decision.answer, Answer::Proved, "{text}");
        decision.stack_pointer.map(|asked| {
            let (answer, times) = asked.unwrap();
            // Random inputs alone never say yes.
            assert_eq!(answer == Answer::Proved, times.bits.is_some(), "{text}");
            answer
        })
    };
    let replaced = |old: &str, sum: &str| {
        format!(
            "select sum\n {sum}\n CMP_R rn={old} rm={old}\n \
             ADD_R_COND rd={old} -> $dst rn={old} rm=sp cond=eq"
        )
    };
    let safe = decision(&replaced("$a", "(add $a sp)"));
    assert_eq!(safe, Some(Answer::Proved));
    // The same through a value in between.
    let twice = "select sum\n (add (add $a sp) sp)\n CMP_R rn=$a rm=$a\n \
                 ADD_R_COND rd=$a -> $t rn=$a rm=sp cond=eq\n \
                 ADD_R_COND rd=$t -> $dst rn=$t rm=sp cond=eq";
    decision(twice);
    // The old value can never be there.
    let never = decision(&replaced("r5", "(add r5 sp)"));
    assert!(!matches!(never, Some(Answer::Proved)), "{never:?}");
}

/// An operand can read the stack pointer although the pattern does not name it. A result
/// that replaces another value is a copy of that value first, so it must stay out of the
/// stack pointer unless the old value is there too.
#[test]
fn a_result_stays_out_of_a_stack_pointer_that_an_operand_reads() {
    // The counterexample had `$u`, `$w` and `$j` in one register and `$dst` in the stack
    // pointer. Neither proof had both at once, so the rule was proved.
    let arm = |is_condition: bool| {
        let (mut machine, abi) = (isa_arm::machine(), isa_arm::abi::aapcs32());
        let effects = &mut instruction(&mut machine, "multiply_ops_mul").effects;
        // Both effects need the condition of the instruction.
        let mut kept = effects[0].clone();
        let [rd, rm, rn, rs] = ["rd_addr", "rm_addr", "rn_addr", "rs_addr"]
            .map(|field| read_register_field(field, 32));
        let gap = sub(rm, rn);
        let same = equal(number_of("rd_addr"), number_of("rn_addr"));
        let gap = match is_condition {
            true => select(same, gap, constant(0, 32)),
            false => gap,
        };
        for (effect, new, field) in [
            (&mut effects[0], add(rs, gap), "rs_addr"),
            (&mut kept, rd, "rd_addr"),
        ] {
            let Effect::WriteRegister {
                register, value, ..
            } = effect
            else {
                panic!("a multiplication writes its result first");
            };
            *register = register_field(field);
            *value = new.into();
        }
        effects.push(kept);
        (machine, abi)
    };
    let combined = |end: &str| {
        format!(
            "select s\n (copy $a)\n MOV_R rd=$u rm=sp\n MOV_R rd=$w rm=sp\n \
             MLA rd=$u -> $j rm=sp rs=$a -> {end}"
        )
    };
    // The random tester called the other rules wrong, which are right by luck: the value of
    // the operand in the stack pointer does not matter.
    let toy = || {
        let (mut machine, abi) = toymin();
        let [old, a, b] = ["rd", "ra", "rb"].map(|field| read_register_field(field, 32));
        let same = |x, y| equal(number_of(x), number_of(y));
        let taken = select(same("ra", "rb"), sub(b.clone(), a.clone()), a.clone());
        instruction(&mut machine, "xor").effects = vec![Effect::write_register(
            register_field("rd"),
            sub(old.clone(), taken),
        )];
        let either = select(same("rb", "rd"), a.clone(), sub(a, b));
        instruction(&mut machine, "or").effects = vec![
            Effect::write_register(register_field("rd"), either),
            Effect::write_register(register_field("ra"), old),
        ];
        (machine, abi)
    };
    let one = |old: &str, other: &str| {
        format!("select s\n (sub {old} {other})\n XOR rd={old} -> $dst ra={other} rb=sp")
    };
    let through = "select s\n (sub r5 r5)\n OR rd=r5 -> $t ra=sp -> $u rb=sp\n \
                   XOR rd=$u -> $dst ra=r5 rb=sp";
    let cases = [
        (arm(true), combined("$dst rn=$w"), "$a"),
        (arm(false), combined("$dst rn=$w"), "$a"),
        (toy(), one("$c", "r5"), "$c"),
        (toy(), one("r5", "r6"), "r5"),
        (toy(), through.into(), "$u"),
    ];
    for ((machine, abi), text, old) in cases {
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let sp = model.abi.registers.stack_pointer;
        let rule = &RuleSet::parse(&model, &text).unwrap().rules[0];
        let old = match old.strip_prefix('$') {
            Some(name) => Place::Virtual(name.into()),
            None => Place::Fixed(model.abi.registers.named(old).unwrap().register),
        };
        let registers = Registers::new(&model, rule).unwrap();
        // The proofs and the tester follow these.
        let is_kept = registers.conditions().any(|apart| {
            apart.written == Place::Virtual(RESULT.into())
                && apart.other == Place::Fixed(sp)
                && apart.copied.as_ref() == Some(&old)
        });
        assert!(is_kept, "{text}");
        let mut rng = StdRng::seed_from_u64(1);
        for _ in 0..RUNS {
            let choice = registers.assign(&mut rng).unwrap();
            let is_there = |place: &Place| match place {
                Place::Virtual(name) => choice[name] == sp,
                Place::Fixed(register) => *register == sp,
            };
            assert!(choice[RESULT] != sp || is_there(&old), "{text}: {choice:?}");
        }
        // This fails if the tester contradicts the proof.
        let answer = decide(&model, rule, None, LIMIT).expect(&text).answer;
        assert_eq!(answer, Answer::Proved, "{text}");
    }
    passes(arm(true), &combined("$t rn=$w\n MOV_R rd=$dst rm=$t"));
}

/// Whether a result may be in the stack pointer is never a guess. A missing answer is
/// different from a proved "no".
#[test]
fn a_mark_needs_an_answer() {
    let (machine, abi) = (isa_arm::machine(), isa_arm::abi::aapcs32());
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let copy = "select copy\n (copy $a)\n MOV_R rd=$dst rm=$a\n";
    let eq = "select is_equal\n (eq $a $b)\n CMP_R rn=$a rm=$b\n MOV_I rd=$zero imm=0\n \
              MOV_I_COND rd=$zero -> $dst imm=1 cond=eq\n";
    let mark = |text: &str, limit| {
        let mut set = RuleSet::parse(&model, text).unwrap();
        prover::mark(&model, &mut set, limit)?;
        Ok::<_, String>(
            set.rules
                .iter()
                .map(|rule| rule.moves_sp)
                .collect::<Vec<_>>(),
        )
    };
    assert_eq!(
        mark(copy, Duration::ZERO),
        Ok(vec![Some(StackPointer::May)])
    );
    let both = [copy, eq].concat();
    assert_eq!(mark(&both, LIMIT), Ok(vec![Some(StackPointer::May); 2]));
    let late = [StackPointer::May, StackPointer::Unknown].map(Some);
    assert_eq!(mark(&both, Duration::ZERO), Ok(late.to_vec()));

    // `mark_all` does not accept that. It asks again, but only about what is missing.
    let mark_all = |marks: [Option<StackPointer>; 2], limit| {
        let mut set = RuleSet::parse(&model, &both).unwrap();
        for (rule, mark) in set.rules.iter_mut().zip(marks) {
            rule.moves_sp = mark;
        }
        prover::mark_all(&model, &mut set, limit)?;
        Ok::<_, String>([0, 1].map(|index: usize| set.rules[index].moves_sp))
    };
    let may = [Some(StackPointer::May); 2];
    let known = [StackPointer::MustNot, StackPointer::May].map(Some);
    for missing in [late, [None; 2]] {
        assert_eq!(mark_all(missing, LIMIT), Ok(may));
        let error = mark_all(missing, Duration::ZERO).unwrap_err();
        assert!(error.ends_with("within 0ns: is_equal"), "{error}");
    }
    assert_eq!(mark_all(known, Duration::ZERO), Ok(known));

    // If the prover cannot describe the rule, its result is never there.
    let (mut machine, abi) = toymin();
    let [old, a, b] = ["rd", "ra", "rb"].map(|field| read_register_field(field, 32));
    let sum = sub(add(old, a), b);
    let changed = Effect::write_register(fixed_register(Register(3), 4), constant(0, 32));
    instruction(&mut machine, "add").effects =
        vec![Effect::write_register(register_field("rd"), sum), changed];
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let text = "select copy\n (copy $a)\n ORI rd=$t ra=$a imm=0\n \
                ADD rd=$t -> $dst ra=$a rb=$a\n";
    let mut set = RuleSet::parse(&model, text).unwrap();
    let there = prover::stack_pointer(&model, &set.rules[0], None, LIMIT);
    assert!(
        matches!(there, Ok(Some((Answer::Unsupported(_), _)))),
        "{there:?}"
    );
    prover::mark(&model, &mut set, LIMIT).unwrap();
    assert_eq!(set.rules[0].moves_sp, Some(StackPointer::MustNot));
}

/// Which rules the question is about, and that only `$dst` is put in the stack pointer.
#[test]
fn the_question_is_about_the_result() {
    let (machine, abi) = (isa_arm::machine(), isa_arm::abi::aapcs32());
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let rule = |text: &str| RuleSet::parse(&model, text).unwrap().rules.remove(0);
    let ask = |rule: &Rule| {
        let answer = prover::stack_pointer(&model, rule, None, LIMIT)?;
        Ok::<_, String>(answer.map(|(answer, _)| answer))
    };

    // The copy of `$a` is an unsafe step, unless `$a` is in the stack pointer already.
    let mut sum = rule(
        "select add\n (add $a #c)\n if c > 0 && c <= 200 && (c & 7) == 0\n \
         CMP_R rn=$a rm=$a\n ADD_I_COND rd=$a -> $dst rn=$a imm=c cond=eq",
    );
    let answer = ask(&sum);
    assert!(matches!(answer, Ok(Some(Answer::Wrong(_)))), "{answer:?}");
    // The answer is there already. That `$a` can be in the stack pointer is no question.
    sum.moves_sp = Some(StackPointer::MustNot);
    assert_eq!(ask(&sum), Ok(None));
    // Only the result can be there.
    let number = "select number\n (value #c)\n if c >= 0 && c <= 200\n MOV_I rd=$t imm=0\n \
                  CMP_R rn=$t rm=$t\n ADD_I_COND rd=$t -> $dst rn=$t imm=c cond=eq";
    let answer = ask(&rule(number));
    assert!(matches!(answer, Ok(Some(_))), "{answer:?}");

    // An error is no answer, such as one about a rule that the rule check refuses.
    let mut twice = rule(number);
    let Action::Select(steps) = &mut twice.action else {
        panic!("it has instructions");
    };
    steps.push(steps[2].clone());
    let error = ask(&twice).expect_err("it is not a rule");
    let what = "`$dst` has a value already";
    assert!(error.contains(what), "{error}");
    let mut set = RuleSet::parse(&model, number).unwrap();
    set.rules[0] = twice;
    let error = prover::mark_missing(&model, &mut set, LIMIT).unwrap_err();
    assert!(error.contains(what), "{error}");
}

/// The compiler never puts a result in the stack pointer that gets there in unsafe
/// steps. Its own copies count. These are all of the hand-written rules like that.
#[test]
fn results_that_are_never_the_stack_pointer() {
    let never_in = |(machine, abi): common::Toy, text: &str| {
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let mut set = RuleSet::parse(&model, text).unwrap();
        let can_be_sp = |rule: &Rule| {
            let registers = Registers::new(&model, rule).unwrap();
            let mut classes = registers.classes();
            let result = classes.find(|(name, _)| *name == RESULT);
            let sp = model.abi.registers.stack_pointer;
            result.is_some_and(|(_, class)| class.contains(&sp))
        };
        assert!(set.rules.iter().all(|rule| rule.moves_sp.is_none()));
        let before: Vec<_> = set.rules.iter().map(can_be_sp).collect();
        prover::mark(&model, &mut set, LIMIT).unwrap();
        let mut never = vec![];
        for (rule, before) in set.rules.iter().zip(before) {
            let may_be_sp = rule.may_move_sp().expect("every rule has a mark");
            assert_ne!(rule.moves_sp, Some(StackPointer::Unknown), "{}", rule.name);
            assert_eq!(can_be_sp(rule), before && may_be_sp, "{}", rule.name);
            if before && !may_be_sp {
                never.push(rule.name.clone());
            }
        }
        never.join(" ")
    };
    let never = |isa: &str, toy: common::Toy| {
        let text = std::fs::read_to_string(common::hand_written::rule_file(isa)).unwrap();
        never_in(toy, &text)
    };
    let selects = "select_ltu select_leu select_gtu select_geu select_lts select_les select_gts \
                   select_ges";
    let arm = (isa_arm::machine(), isa_arm::abi::aapcs32());
    assert_eq!(
        never("arm7tdmi", arm),
        format!("add_late add_too_high_first select_product select_eq select_ne {selects}")
    );
    let toymixed = (toy_isas::toymixed::machine(), toy_isas::toymixed::abi());
    assert_eq!(
        never("toymixed", toymixed),
        format!("select_eq_zero select_ne_zero select_eq select_ne {selects}")
    );
    assert_eq!(never("lanai", lanai()), "");
    assert_eq!(
        never("or1k", (isa_or1k::machine(), isa_or1k::abi::abi())),
        ""
    );
    assert_eq!(
        never("rv32im", (isa_riscv::machine(), isa_riscv::abi::ilp32())),
        ""
    );
    assert_eq!(never("toyflags", toyflags()), "");
    assert_eq!(never("toymin", toymin()), "");
    assert_eq!(never("toyshort", toyshort()), "");
    // `$t` needs a register besides those of `$dst` or `$a`, but the instruction that
    // replaces it reads the stack pointer. So if `$dst` were there, the copy of the old
    // value would destroy what that instruction reads.
    let reading = "
        select late_sp
          (add $a $b)
          CMP_R rn=$a rm=$a
          ADD_R rd=$t rn=$a rm=$b
          ADD_R_COND rd=$t -> $dst rn=$t rm=sp cond=ne
          CMP_R rn=$t rm=$t

        select odd_add
          (add $a $b)
          CMP_R rn=$a rm=$a
          MOV_R_COND rd=$a -> $t rm=sp cond=ne
          ADD_R_COND rd=$t -> $dst rn=$a rm=$b cond=eq
        ";
    let arm = (isa_arm::machine(), isa_arm::abi::aapcs32());
    assert_eq!(never_in(arm, reading), "late_sp odd_add");
}

/// An example says which of the two ways to insert a rule failed, from random inputs and
/// from the solver.
#[test]
fn an_example_says_how_the_rule_is_inserted() {
    let (machine, abi) = (isa_arm::machine(), isa_arm::abi::aapcs32());
    let model = TargetModel::derive(&machine, &abi).unwrap();
    // This question is only about one register for each value.
    let text = include_str!("../../../tests/unproved-rules/arm7tdmi.rules");
    let set = RuleSet::parse(&model, text).unwrap();
    let rule = set
        .rules
        .iter()
        .find(|rule| rule.name == "add_late")
        .unwrap();
    let tested = test_within(&model, rule, About::StackPointer, RUNS, Duration::MAX);
    let solved = prover::solve(&model, rule, About::StackPointer, LIMIT);
    let (Err(Failure::Example(tested)), Ok(Answer::Wrong(solved))) = (&tested, &solved) else {
        panic!("{tested:?} {solved:?}");
    };
    for example in [tested, solved] {
        assert!(example.contains(INSERTED_AS_ONE), "{example}");
        assert!(!example.contains(INSERTED_SEPARATELY), "{example}");
    }
}

/// The compiler copies the old value of a changed operand first.
#[test]
fn a_copy_moves_the_stack_pointer_too() {
    let (mut machine, abi) = toymin();
    // Both of the others are `$b` below.
    let [a, b, old] = ["ra", "rb", "rd"].map(|field| read_register_field(field, 32));
    let other = select(equal(a.clone(), constant(0, 32)), b, a);
    let sum = add(old, other);
    instruction(&mut machine, "add").effects =
        vec![Effect::write_register(register_field("rd"), sum)];
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let rule =
        |old: &str| format!("select add\n (add {old} $b) -> sp\n ADD rd={old} -> sp ra=$b rb=$b");
    fails(&model, &rule("$a"), "in unsafe steps");
    passes(&model, &rule("sp"));
}

#[test]
fn flags_are_no_values() {
    for rule in [
        "select wrong\n (store32 $v flag_z)\n SW rs=$v imm=0 ra=$v",
        "rewrite wrong\n (copy $a)\n (add $a flag_z)",
        "select wrong\n (copy $a) -> flag_z\n CMP ra=$a rb=$a",
    ] {
        fails(toyflags(), rule, "its width is 1 and not 32");
    }
}

#[test]
fn words_near_the_code() {
    let rule = |pattern: &str, word: &str| {
        format!("select wrong\n {pattern}\n LDPC rd=$dst target=pool({word})")
    };
    passes(toyshort(), &rule("(value #c)", "c"));
    passes(toyshort(), &rule("(value @s)", "@s"));
    is_wrong(
        answer(toyshort(), &rule("(value #c)", "c + (c == 123456789)")),
        &["#c = 0x75bcd15"],
    );
    // The word is not the pattern's own memory.
    fails(
        toyshort(),
        "select wrong\n (load32 $a)\n LDPC rd=$t target=pool(1)\n LW rd=$dst imm=0 rb=$a\n \
         LW rd=$u imm=0 rb=$a",
        "instead of",
    );
}

/// The rule check relies on the model's list of accesses. If that misses one, the
/// prover still finds it.
#[test]
fn only_the_word_near_the_code_is_no_access() {
    let (mut machine, abi) = toyshort();
    let sp = machine.isa.sp.register;
    let mut registers = machine.isa.registers.iter();
    let flag = registers.find(|register| register.width == 1).unwrap();
    let [sp, flag] = [sp, *flag].map(|r| (r.identifier.into(), r.identifier_width.into()));
    // Aligned, so that nothing else is wrong.
    let address = and_expr(
        read_fixed_register(Register(sp.0), sp.1, 32),
        constant(0xffff_fffc, 32),
    );
    let loaded = read_memory(address, 32);
    let effect = Effect::write_register(
        fixed_register(Register(flag.0), flag.1),
        extract(loaded, 0, 0),
    );
    instruction(&mut machine, "ldpc").effects.push(effect);
    let mut model = TargetModel::derive(&machine, &abi).unwrap();
    let mut forms = model.syntax.forms.iter();
    let ldpc = forms.position(|form| form.form.name == "LDPC").unwrap();
    let rule = "select constant\n (value #c)\n LDPC rd=$dst target=pool(c)";
    let refused = RuleSet::parse(&model, rule).unwrap_err();
    assert!(refused.contains("not the distance"), "{refused}");
    let listed = &mut model.instructions[ldpc].memory;
    let pc = Base::Fixed(machine.isa.pc);
    listed.retain(|access| access.address.as_ref().is_some_and(|a| a.base == pc));
    assert_eq!(listed.len(), 1);
    is_wrong(answer_in(&model, rule), &["unmapped"]);
}

/// A branch that is not taken continues after its delay slot.
#[test]
fn delay_slots() {
    let branch = |bytes: u32| {
        let (mut machine, abi) = toyflags();
        let pc = machine.isa.pc;
        let width = pc.identifier_width.into();
        let address = read_fixed_register(Register(pc.identifier), width, 32);
        let branch = instruction(&mut machine, "beq");
        let [Effect::WriteRegister { guard, value, .. }] = &branch.effects[..] else {
            panic!("a branch has one effect");
        };
        let next = add(address, constant(bytes.into(), 32));
        let target = select(guard.clone(), known(value), next);
        branch.effects = vec![Effect::write_register(
            fixed_register(Register(pc.identifier), width),
            target,
        )];
        (machine, abi)
    };
    let rule = "select branch_eq\n (branch (eq $a $b) @l)\n CMP ra=$a rb=$b\n BEQ target=@l";
    passes(toyflags(), rule);
    let (machine, abi) = toyflags();
    let original = TargetModel::derive(&machine, &abi).unwrap();
    // The first two run the slot twice or skip an instruction.
    for (bytes, is_right) in [(4, false), (12, false), (8, true)] {
        let (machine, abi) = branch(bytes);
        let mut model = TargetModel::derive(&machine, &abi).unwrap();
        // The new model does not see that this is still a branch.
        model.instructions = original.instructions.clone();
        let answer = answer_in(&model, rule);
        match is_right {
            true => assert_eq!(answer, Ok(Answer::Proved)),
            false => is_wrong(answer, &["instead of"]),
        }
    }
    // Nothing of a rule can stand in the slot.
    fails(
        toyflags(),
        &format!("{rule}\n ADD rd=$t ra=$a rb=$b"),
        "it changes the PC",
    );
}

/// Nothing says that the stack pointer is aligned here, or what is in a register
/// that is usually 0.
#[test]
fn fixed_facts() {
    // The random tester only has aligned stack pointers.
    is_wrong(
        answer(toymin(), "select wrong\n (and sp -4)\n MOV rd=$dst ra=sp"),
        &["instead of"],
    );
    let riscv = || (isa_riscv::machine(), isa_riscv::abi::ilp32());
    passes(
        riscv(),
        "select small\n (value #c)\n ADDI rd=$dst rs1=zero imm=c",
    );
    fails(
        riscv(),
        "select wrong\n (add sp #c)\n ADDI rd=$dst rs1=zero imm=c",
        "instead of",
    );
    // The assembler puts instructions at multiples of 4, and nothing more is known.
    let address = |bits: u32| {
        format!("select address\n (value 0)\n AUIPC rd=$t imm=0\n ANDI rd=$dst rs1=$t imm={bits}")
    };
    passes(riscv(), &address(3));
    is_wrong(answer(riscv(), &address(4)), &["gives 0x4 instead of"]);
}

/// Each point of "How an undefined result spreads" in docs/decisions.md.
#[test]
fn undefined_results() {
    let wrong = [
        // The replacement is undefined for `$b` = 0, and the pattern is not.
        ("(shl $a $b)", "(shl (shl $a 1) (sub $b 1))"),
        // A value that seems not to matter spreads too.
        ("(copy $a)", "(or $a (and (shl $a 32) 0))"),
        // `select` computes its condition,
        ("(copy $a)", "(select (eq (shl $a 32) 0) $a $a)"),
        // and here it chooses the undefined value.
        ("(ctlz $a)", "(select (eq $a 1) 31 (ctlznz $a))"),
        // An undefined value as an address or to store,
        ("(load8u $a)", "(load8u (add $a (and (shl $a 32) 0)))"),
        (
            "(store32 $a $b)",
            "(store32 $a (or $b (and (shl $b 32) 0)))",
        ),
        (
            "(store32 $a $b)",
            "(store32 (or $a (and (shl $b 32) 0)) $b)",
        ),
        // and to decide a branch.
        (
            "(branch (eq $a $b) @l)",
            "(branch (eq (shru $a 32) (shru $b 32)) @l)",
        ),
        // A division traps, also if its result is not chosen.
        (
            "(copy $a)",
            "(select (eq $b 0) $a (select (eq $b $b) $a (divu $a $b)))",
        ),
        // The pattern has a result where it does not choose the undefined value.
        (
            "(select (ltu $b 32) (shl $a $b) 7)",
            "(select (ltu $b 32) (shl $a $b) 8)",
        ),
        ("(select (ltu $b 32) (shl $a $b) 7)", "(shl $a $b)"),
        ("(select (eq $a 0) 32 (ctlznz $a))", "(ctlznz $a)"),
    ];
    for (pattern, replacement) in wrong {
        let pattern = pattern.replace("(copy $a)", "(or $a (and $b 0))");
        let rule = format!("rewrite wrong\n {pattern}\n {replacement}");
        fails(toymin(), &rule, "for ");
    }
    let right = [
        ("(ctlz $a)", "(select (eq $a 0) 32 (ctlznz $a))"),
        ("(cttz $a)", "(select (eq $a 0) 32 (cttznz $a))"),
        // Any result will do where that of the pattern is undefined.
        ("(shl $a $b)", "(shl $a (and $b 31))"),
        ("(ctlznz $a)", "(ctlz $a)"),
        ("(shl $a $b)", "(select (ltu $b 32) (shl $a $b) 7)"),
        (
            "(select (ltu $b 32) (shl $a $b) 7)",
            "(select (ltu $b 32) (shl $a (and $b 31)) 7)",
        ),
        // A division by 0 is undefined on both sides.
        ("(divu $a $b)", "(select (eq $b 0) 5 (divu $a $b))"),
    ];
    for (pattern, replacement) in right {
        passes(
            toymin(),
            &format!("rewrite right\n {pattern}\n {replacement}"),
        );
    }

    // The same for instructions. This one uses only the lowest 5 bits of `$b`, so it
    // is wrong exactly where `shl` is undefined and not chosen.
    let shift = |pattern: &str| format!("select shift\n {pattern}\n SLL rd=$dst ra=$a rb=$b");
    let pattern = "(select (ltu $b 32) (shl $a $b) 0)";
    fails(toymin(), &shift(pattern), "$b = ");
    passes(toymin(), &shift("(shl $a $b)"));
}

/// Whether a division by an undefined number is undefined itself depends on the
/// side: each assumes the worst for the rule.
#[test]
fn divisions_by_undefined_numbers() {
    let undefined = "(divu $a (shl 1 $b))";
    // Where `$b` is 32, the pattern only has no defined result. So the replacement
    // must not divide by 0.
    fails(
        toymin(),
        &format!("rewrite wrong\n {undefined}\n (divu $a (select (ltu $b 32) (shl 1 $b) 0))"),
        "for ",
    );
    // The replacement might divide by 0, because `shl` can give anything.
    fails(
        toymin(),
        &format!("rewrite wrong\n (shru $a $b)\n {undefined}"),
        "for ",
    );
    passes(
        toymin(),
        &format!("rewrite right\n {undefined}\n (shru $a (and $b 31))"),
    );
    // The operand that is calculated here is never 0, but `shl` can give anything.
    fails(
        toymin(),
        "rewrite wrong\n (divu $a (or (shl $c $b) 1))\n (divu $a (or 1 (shl $c $b)))",
        "for ",
    );
    // For `$b` = 32 and `$c` = 0, LLVM only says that the result is undefined.
    fails(
        toymin(),
        "rewrite wrong\n (divu (shl $a $b) $c)\n (divu (shl $a (and $b 31)) $c)",
        "for ",
    );
}

/// The prover knows that `a = (a / b) * b + a % b`. It must use this for the same
/// numbers, the same signs and no division by 0.
#[test]
fn remainders_from_divisions() {
    let rewrite = |pattern: &str, replacement: &str, signs: [&str; 2]| {
        let [same, other] = signs;
        let text = format!("rewrite rule\n {pattern}\n {replacement}");
        let text = text.replace("other_div ", &format!("div{other} "));
        let text = text.replace("other_rem ", &format!("rem{other} "));
        let text = text.replace("div ", &format!("div{same} "));
        text.replace("rem ", &format!("rem{same} "))
    };
    let signs = [["u", "s"], ["s", "u"]];
    // `$b` is never 0 or -1 here.
    let odd = "(or (and $b 0xffff) 1)";
    let right = [
        ("(rem $a $b)", "(sub $a (mul (div $a $b) $b))"),
        ("(rem $a $b)", "(sub $a (mul $b (div $a $b)))"),
        ("(rem $a #c)", "(sub $a (mul (div $a #c) #c))"),
        ("(sub $a (mul (div $a $b) $b))", "(rem $a $b)"),
        ("(mul (div $a $b) $b)", "(sub $a (rem $a $b))"),
        (
            "(or $a (and $b 0))",
            "(add (mul (div $a ODD) ODD) (rem $a ODD))",
        ),
    ];
    for (pattern, replacement) in right {
        for signs in signs {
            let replacement = replacement.replace("ODD", odd);
            passes(toymin(), &rewrite(pattern, &replacement, signs));
        }
    }
    // Each division has a fact of its own.
    let two = rewrite(
        "(add (rem $a $b) (rem $c $d))",
        "(add (sub $a (mul (div $a $b) $b)) (sub $c (mul (div $c $d) $d)))",
        ["u", "s"],
    );
    passes(toymin(), &two);
    let wrong = [
        // Another operand in the product or the difference
        ("(rem $a $b)", "(sub $a (mul (div $a $b) $a))"),
        ("(rem $a $b)", "(sub $b (mul (div $a $b) $b))"),
        ("(rem $a $b)", "(sub (mul (div $a $b) $b) $a)"),
        // Another division
        ("(rem $a $b)", "(sub $a (mul (other_div $a $b) $b))"),
        ("(rem $a $b)", "(sub $a (mul (div $b $a) $b))"),
        ("(rem $a $b)", "(sub $a (mul (div $a (or $b 1)) (or $b 1)))"),
        (
            "(or (rem $a $c) (and $b 0))",
            "(sub $a (mul (div $a $b) $b))",
        ),
        ("(rem $a #c)", "(sub $a (mul (div $a #c) #(c + 1)))"),
        // Another operation
        ("(rem $a $b)", "(add $a (mul (div $a $b) $b))"),
        ("(rem $a $b)", "(sub $a (div $a $b))"),
        ("(rem $a $b)", "(other_rem $a $b)"),
        // The pattern is defined if `$b` is 0. The fact would be about the right
        // numbers.
        (
            "(or $a (and $b 0))",
            "(add (mul (div $a $b) $b) (rem $a $b))",
        ),
        // The quotient is of other numbers than the remainder.
        (
            "(or $a (and $b 0))",
            "(add (mul (div $a ODD) $b) (rem $a ODD))",
        ),
        (
            "(or $a (and $b 0))",
            "(add (mul (div $a ODD) ODD) (other_rem $a ODD))",
        ),
    ];
    for (pattern, replacement) in wrong {
        for signs in signs {
            let replacement = replacement.replace("ODD", odd);
            fails(toymin(), &rewrite(pattern, &replacement, signs), "for ");
        }
    }
    // The remainder has the sign of the dividend, and not that of the divisor.
    let negative = "(lts (xor $a $b) 0)";
    for (right, flipped) in [
        ("(rems $a $b)", "(sub 0 (rems $a $b))"),
        (
            "(sub $a (mul (divs $a $b) $b))",
            "(sub (mul (divs $a $b) $b) $a)",
        ),
    ] {
        let rule = format!("rewrite wrong\n (rems $a $b)\n (select {negative} {flipped} {right})");
        fails(toymin(), &rule, "for ");
    }

    // Each is wrong for a single number, which random inputs do not find. The
    // solver may need long for the example, but must never call it proved.
    let [a, b] = [
        "(select (eq $a 0x12345678) 0 $a)",
        "(select (eq $b 0x7654321) 8 $b)",
    ];
    for (pattern, replacement) in [
        ("(rem $a $b)", "(sub $a (mul (div $a $b) B))"),
        ("(rem $a $b)", "(sub A (mul (div $a $b) $b))"),
        ("(rem $a $b)", "(sub $a (mul (div A $b) $b))"),
        (
            "(rem $a #c)",
            "(sub $a (mul (div $a #c) #(c + (c == 0x7654321))))",
        ),
    ] {
        for signs in signs {
            let replacement = replacement.replace('A', a).replace('B', b);
            let text = rewrite(pattern, &replacement, signs);
            let answer = toymin().with(|model| {
                let set = RuleSet::parse(model, &text).unwrap();
                prove(model, &set.rules[0], Duration::from_secs(3))
            });
            let is_open = matches!(answer, Ok(Answer::Wrong(_) | Answer::Unknown(_)));
            assert!(is_open, "{answer:?} for {text}");
        }
    }
}

/// The same with instructions. Their operands are values in registers.
#[test]
fn remainders_from_division_instructions() {
    let riscv = || (isa_riscv::machine(), isa_riscv::abi::ilp32());
    let single = |divide: &str, instruction: &str| {
        format!(
            "select rule\n (sub $a (mul ({divide} $a $b) $b))\n \
             {instruction} rd=$dst rs1=$a rs2=$b"
        )
    };
    passes(riscv(), &single("divu", "REMU"));
    passes(riscv(), &single("divs", "REM"));
    fails(riscv(), &single("divs", "REMU"), "instead of");
    fails(riscv(), &single("divu", "REM"), "instead of");
    fails(riscv(), &single("divu", "DIVU"), "instead of");

    for [divide, factor, subtract] in [
        ["DIV", "$b", "SUB"],
        ["REMU", "$b", "SUB"],
        ["DIVU", "$a", "SUB"],
        ["DIVU", "$q", "SUB"],
        ["DIVU", "$b", "ADD"],
    ] {
        let wrong = format!(
            "select wrong\n (remu $a $b)\n {divide} rd=$q rs1=$a rs2=$b\n \
             MUL rd=$p rs1=$q rs2={factor}\n {subtract} rd=$dst rs1=$a rs2=$p"
        );
        fails(riscv(), &wrong, "instead of");
    }
}

/// Knowing the fact about division does not hide what depends on the choice of
/// registers.
#[test]
fn remainders_in_shared_registers() {
    let right = || (isa_riscv::machine(), isa_riscv::abi::ilp32());
    let unless_same = |[x, y]: [&str; 2]| {
        let (mut machine, abi) = right();
        let effects = &mut instruction(&mut machine, "remu").effects;
        let [Effect::WriteRegister { value, .. }] = &mut effects[..] else {
            panic!("it only writes its result");
        };
        let same = equal(number_of(x), number_of(y));
        let right = known(value);
        *value = select(same, not_expr(right.clone()), right).into();
        (machine, abi)
    };
    let one_step = "select one_step\n (sub $a (mul (divu $a $b) $b))\n REMU rd=$dst rs1=$a rs2=$b";
    let two_steps = "select two_steps\n \
                     (sub (add $a 1) (mul (divu (add $a 1) $b) $b))\n \
                     ADDI rd=$t rs1=$a imm=1\n REMU rd=$dst rs1=$t rs2=$b";
    for (fields, places) in [
        (["rd", "rs1"], ["$a in", "$dst in"]),
        (["rd", "rs2"], ["$b in", "$dst in"]),
        (["rs1", "rs2"], ["$a in", "$b in"]),
    ] {
        is_wrong(answer(unless_same(fields), one_step), &places);
        // Here, `$t` and `$b` can only share a register in the second way of choosing,
        // and the solver does not find equal values for them in time.
        if fields != ["rs1", "rs2"] {
            let places = places.map(|place| place.replace("$a", "$t"));
            let places = places.each_ref().map(String::as_str);
            is_wrong(answer(unless_same(fields), two_steps), &places);
        }
    }
    passes(right(), one_step);
    passes(right(), two_steps);
}

/// Every instruction here does what the rule needs and one thing more. The model
/// says nothing about it, as if the model had a mistake. Without that, most of
/// these are refused before the proof.
#[test]
fn one_thing_too_many() {
    let sum = || add(read_register_field("ra", 32), read_register_field("rb", 32));
    let rule = "select wrong\n (add $a $b)\n ADD rd=$dst ra=$a rb=$b";
    let hides = |target: common::Toy, name: &str, rule: &str, extra: &str| {
        let (machine, abi) = target;
        let mut model = TargetModel::derive(&machine, &abi).unwrap();
        let forms = &model.syntax.forms;
        let form = forms.iter().position(|form| form.form.name == name);
        let implicit = &mut model.instructions[form.unwrap()].implicit;
        let known = implicit.len();
        implicit.retain(|(register, _)| {
            let role = abi.registers.get(*register);
            role.is_none_or(|role| role.name != extra)
        });
        assert_eq!(implicit.len(), known - 1, "{extra}");
        is_wrong(answer_in(&model, rule), &["it changed", extra]);
    };
    // Each flag on its own.
    for flag in ["flag_z", "flag_n", "flag_c", "flag_v"] {
        hides(toyflags(), "ADD", rule, flag);
    }
    let or1k = || (isa_or1k::machine(), isa_or1k::abi::abi());
    // Its number has as many bits as those of the 32-bit registers.
    for flag in ["sr_cy", "sr_ov"] {
        let rule = "select wrong\n (add $a $b)\n ADD rd=$dst ra=$a rb=$b";
        hides(or1k(), "ADD", rule, flag);
    }
    // The stack pointer, the return address, one that a function must keep, and
    // one that it need not keep.
    for number in [14, 15, 10, 3] {
        let (mut machine, abi) = toymin();
        let register = fixed_register(Register(number), 4);
        let is_other = not_expr(equal(number_of("rd"), constant(number.into(), 4)));
        let changed = add(
            read_fixed_register(Register(number), 4, 32),
            constant(1, 32),
        );
        instruction(&mut machine, "add").effects = vec![
            Effect::write_register(register_field("rd"), sum()),
            // Nothing may write the result twice.
            Effect::write_register_if(is_other, register, changed),
        ];
        let role = abi.registers.roles.iter();
        let mut role = role.filter(|role| u32::from(role.register.identifier) == u32::from(number));
        let actual = role.next().unwrap().name.clone();
        hides((machine, abi), "ADD", rule, &actual);
    }
}

/// The second instruction undoes what the first one does to a flag. But LLVM can
/// put others between them, so the generator must still know. Without this mistake
/// in the model, the rule is refused before the proof.
#[test]
fn changes_that_are_undone() {
    let (mut machine, abi) = toyflags();
    let role = abi.registers.roles.iter().find(|r| r.name == "flag_z");
    let flag = role.unwrap().register;
    let width = u16::from(flag.identifier_width);
    let old = read_fixed_register(Register(flag.identifier), width, 1);
    for (name, calculate) in [("add", add as fn(Expr, Expr) -> Expr), ("sub", sub)] {
        let result = calculate(read_register_field("ra", 32), read_register_field("rb", 32));
        let flipped = Effect::write_register(
            fixed_register(Register(flag.identifier), width),
            not_expr(old.clone()),
        );
        instruction(&mut machine, name).effects = vec![
            Effect::write_register(register_field("rd"), result),
            flipped,
        ];
    }
    let mut model = TargetModel::derive(&machine, &abi).unwrap();
    let rule = "select wrong\n (sub (add $a $b) $c)\n ADD rd=$t ra=$a rb=$b\n \
                SUB rd=$dst ra=$t rb=$c";
    for instruction in &mut model.instructions {
        instruction
            .implicit
            .retain(|(register, _)| *register != flag);
    }
    is_wrong(answer_in(&model, rule), &["it changed flag_z"]);
}

/// The same for single bytes of memory, which no model of the target mentions.
#[test]
fn one_byte_too_many() {
    let store = "select wrong\n (store32 $a $v)\n SW rs=$v imm=0 ra=$a";
    let sp = || read_fixed_register(Register(14), 4, 32);
    let base = || read_register_field("ra", 32);
    let byte = |address| Effect::write_memory(address, constant(0, 8), 8);
    let beside = [
        byte(add(base(), constant(4, 32))),
        byte(sub(base(), constant(1, 32))),
        byte(sub(sp(), constant(1, 32))),
        byte(constant(0x1000, 32)),
        // What is there already is still an access.
        Effect::write_memory(
            add(base(), constant(8, 32)),
            read_memory(add(base(), constant(8, 32)), 8),
            8,
        ),
    ];
    for extra in beside {
        let (mut machine, abi) = toymin();
        instruction(&mut machine, "sw").effects.push(extra);
        fails((machine, abi), store, "");
    }
    // Half of the word is right.
    let (mut machine, abi) = toymin();
    let half = extract(read_register_field("rs", 32), 15, 0);
    instruction(&mut machine, "sw").effects = vec![Effect::write_memory(base(), half, 16)];
    fails((machine, abi), store, "");
    // A load that nobody asked for can trap or reach a device.
    fails(
        toymin(),
        "select wrong\n (add $a $b)\n LW rd=$t imm=0 ra=$a\n ADD rd=$dst ra=$a rb=$b",
        "",
    );
}

/// The same for rewrites. Each of these gives the right value.
#[test]
fn rewrites_with_other_accesses() {
    for (pattern, replacement) in [
        (
            "(load32 $a)",
            "(or (load32 $a) (and (load32 (add $a 4)) 0))",
        ),
        ("(load32 $a)", "(or (load32 $a) (load32 $a))"),
        ("(load8u $a)", "(and (load32 $a) 255)"),
        ("(copy $a)", "(or $a (and (load32 $a) 0))"),
        ("(and (load32 $a) 0)", "(value 0)"),
        ("(store32 $a $v)", "(store32 (add $a 4) $v)"),
        ("(store32 $a $v)", "(store8 $a $v)"),
    ] {
        let rule = format!("rewrite wrong\n {pattern}\n {replacement}");
        fails(toymin(), &rule, "");
    }
}

/// The compiler calculates the numbers of a replacement without a check.
#[test]
fn numbers_without_a_value() {
    let rule = |limit| {
        format!("rewrite multiply\n (shl $a #c)\n if c >= 0 && c < {limit}\n (mul $a #(1 << c))")
    };
    passes(toymin(), &rule(64));
    fails(toymin(), &rule(65), "");
    // It does check operands and conditions, and does not use the rule there.
    let add = |condition: &str| {
        format!(
            "select add\n (add $a #c)\n if {condition}\n \
             ADDI rd=$dst ra=$a imm=(1 << c) - (1 << c) + c"
        )
    };
    passes(toymin(), &add("c > 20"));
    passes(toymin(), &add("(1 << c) != 0"));
    fails(toymin(), &add("c > 63"), "applied to none");
}

/// The assembler chooses one of them, and the prover does not know which.
#[test]
fn relocations_that_do_different_things() {
    let (machine, abi) = toymin();
    let text = include_str!("../../../tests/unproved-rules/toymin.rules");
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let set = RuleSet::parse(&model, text).unwrap();
    let rule = set.rules.iter().find(|rule| rule.name == "symbol");
    let known = &abi.elf.relocations;
    let low = known
        .iter()
        .position(|r| r.operator.as_deref() == Some("%lo"));
    let answer_with = |alignment: u32| {
        let mut others = abi.clone();
        let other = Relocation {
            alignment,
            ..known[low.unwrap()].clone()
        };
        others.elf.relocations.push(other);
        let mut model = TargetModel::derive(&machine, &abi).unwrap();
        for operand in model.instructions.iter_mut().flat_map(|i| &mut i.operands) {
            if operand.relocations.contains(&low.unwrap()) {
                operand.relocations.push(known.len());
            }
        }
        model.abi = &others;
        prove(&model, rule.unwrap(), LIMIT)
    };
    assert_eq!(answer_with(1), Ok(Answer::Proved));
    let answer = answer_with(4);
    let Ok(Answer::Unsupported(reason)) = &answer else {
        panic!("{answer:?}");
    };
    assert!(reason.contains("do different things"), "{reason}");
}

/// An instruction that writes a register which LLVM may use for another value. The
/// compiler relies on this for all code that it inserts after registers are chosen: it
/// only looks at flags there. A copy is the most frequent one.
#[test]
fn implicit_writes_are_unsupported() {
    let cases = [
        (
            "add",
            "select sum\n (add $a $b)\n ADD rd=$dst ra=$a rb=$b",
            "`ADD` writes r5",
        ),
        (
            "mov",
            "select copy\n (copy $a)\n MOV rd=$dst ra=$a",
            "`MOV` writes r5",
        ),
    ];
    for (name, rule, expected) in cases {
        passes(toymin(), rule);
        let (mut machine, abi) = toymin();
        let effect = Effect::write_register(fixed_register(Register(5), 4), constant(0, 32));
        instruction(&mut machine, name).effects.push(effect);
        let answer = answer((machine, abi), rule);
        let Ok(Answer::Unsupported(reason)) = &answer else {
            panic!("{answer:?}");
        };
        assert!(reason.contains(expected), "{reason}");
    }
}

#[test]
fn rules_that_never_apply() {
    for text in [
        "select never\n (value #c)\n if c < 0 && c > 0\n LUI rd=$dst imm=c",
        // No constant like this fits in the instruction.
        "select never\n (add $a #c)\n if c > 0x10000\n ADDI rd=$dst ra=$a imm=c",
    ] {
        fails(toymin(), text, "applied to none");
    }
    // Every shift by 32 or more has no result, so there is nothing to compare.
    assert_eq!(
        answer(toymin(), "rewrite never\n (shl $a 32)\n (sub $a $a)"),
        Err("it can never apply".into())
    );
}

/// A limit that is reached is never a proof.
#[test]
fn a_timeout_is_not_a_proof() {
    toymin().with(|model| {
        let text = "select add\n (add $a $b)\n ADD rd=$dst ra=$a rb=$b";
        let set = RuleSet::parse(model, text).unwrap();
        let answer = prove(model, &set.rules[0], Duration::ZERO);
        assert!(matches!(answer, Ok(Answer::Unknown(_))), "{answer:?}");
    });
}

/// Whole numbers get what bits leave open, and nothing else.
#[test]
fn whole_numbers_come_after_bits() {
    let limit = Duration::from_secs(2);
    let ask = |rule: &str, method| {
        // Whole numbers alone take below a second, but a busy computer needs longer.
        let limit = match method {
            Some(Method::WholeNumbers) => Duration::from_secs(20),
            _ => limit,
        };
        toymin().with(|model| {
            let set = RuleSet::parse(model, rule).unwrap();
            solve_with(model, &set.rules[0], About::Rule, method, limit).unwrap()
        })
    };
    let rewrite = |pattern: &str, replacement: &str| {
        format!("rewrite rule\n (divu {pattern})\n ({replacement})")
    };
    let [bits, whole] = [Method::Bits, Method::WholeNumbers].map(Some);

    let right = rewrite("$a $b", "divu (sub $a (remu $a $b)) $b");
    let (answer, times) = ask(&right, None);
    assert_eq!(answer, Answer::Proved);
    assert!(times.bits.unwrap() > limit / 2 && times.whole_numbers.is_some());
    let (answer, times) = ask(&right, bits);
    assert!(matches!(answer, Answer::Unknown(_)), "{answer:?}");
    assert_eq!(times.whole_numbers, None);
    let (answer, times) = ask(&right, whole);
    assert_eq!((answer, times.bits), (Answer::Proved, None));

    // Bits need no help here.
    let (answer, times) = ask("rewrite easy\n (add $a $b)\n (add $b $a)", None);
    assert_eq!((answer, times.whole_numbers), (Answer::Proved, None));

    // The second and third are only wrong if a product wraps around.
    for (pattern, replacement) in [
        ("$a $b", "divu (add $a (remu $a $b)) $b"),
        ("(mul $a $b) $b", "sub (add $a $b) $b"),
        ("(divu $a $b) $c", "divu $a (mul $b $c)"),
    ] {
        let (answer, _) = ask(&rewrite(pattern, replacement), whole);
        is_wrong(Ok(answer), &["$a = 0x", "$b = 0x"]);
    }

    // Also with numbers, and with the result of a comparison. No random inputs run
    // here, so whole numbers alone find each mistake.
    for (pattern, right, wrong) in [
        (
            "divu (divu $a $b) $c",
            "divu (divu $a $c) $b",
            "divu (divu $a $c) $c",
        ),
        ("divu (divu $a 100) 10", "divu $a 1000", "divu $a 1001"),
        (
            "divu (divu $a $b) 3",
            "divu (divu $a 3) $b",
            "divu (divu $a 4) $b",
        ),
        (
            "ltu (remu $a $b) (divu (divu $a $b) $c)",
            "ltu (remu $a $b) (divu (divu $a $c) $b)",
            "ltu (divu (divu $a $c) $b) (remu $a $b)",
        ),
    ] {
        let rule = |replacement| format!("rewrite rule\n ({pattern})\n ({replacement})");
        // The proof with a comparison takes the longest, so it gets the longer limit.
        let methods = match pattern.starts_with("ltu") {
            true => &[whole][..],
            false => &[None, whole],
        };
        for method in methods {
            assert_eq!(ask(&rule(right), *method).0, Answer::Proved, "{pattern}");
            is_wrong(Ok(ask(&rule(wrong), *method).0), &["$a = 0x"]);
        }
    }

    // The answer names an operation that is missing, and bits do not step in.
    let (answer, times) = ask("rewrite and\n (and $a $b)\n (and $b $a)", whole);
    let Answer::Unknown(open) = answer else {
        panic!("{answer:?}");
    };
    assert_eq!(open.reason, "whole numbers do not know `And`");
    // An agent must not hear which method was used.
    assert!(!open.for_agents.contains("numbers"), "{open:?}");
    assert_eq!(times, Default::default());
}

/// A counterexample names every input and what each side gave.
#[test]
fn counterexamples_are_complete() {
    is_wrong(
        answer(
            toymin(),
            "select wrong\n (add (load32 $a) #c)\n LW rd=$t imm=0 ra=$a\n \
             ADDI rd=$dst ra=$t imm=c + (c == 5)",
        ),
        &[
            "gives",
            "instead of",
            "$a = ",
            "#c = 0x5",
            "memory",
            "$a in r",
            "$dst in r",
            "code at",
        ],
    );
}

/// Rules.cpp uses these for every ISA, and no rule mentions them. They are about
/// operations alone, so one ISA is enough.
#[test]
fn facts_that_no_rule_mentions() {
    let mut facts = vec![
        // An address or a copy also matches with an offset of 0.
        ("(copy $a)".to_owned(), "(add $a 0)".to_owned()),
        ("(add $a 0)".into(), "(copy $a)".into()),
    ];
    for (name, operation, _) in OPERATIONS {
        let operands = ["$a", "$b", "$c"][..operation.operands()].join(" ");
        let swapped = operands.replace("$a $b", "$b $a");
        // The solver cannot decide this one. `tests/operations.rs` proves it.
        if operation.commutes() && name != "clmul" {
            facts.push((
                format!("({name} {operands})"),
                format!("({name} {swapped})"),
            ));
        }
        let Operation::Compare(comparison) = operation else {
            continue;
        };
        let given = format!("({name} $a $b)");
        let other = Operation::Compare(comparison.swapped()).name();
        let opposite = Operation::Compare(comparison.opposite()).name();
        let opposite = format!("({opposite} $a $b)");
        facts.extend([
            (given.clone(), format!("({other} $b $a)")),
            (given.clone(), format!("(xor {opposite} 1)")),
            (given.clone(), format!("(select {given} 1 0)")),
            // Also why a branch to one block is the opposite branch to the other.
            (
                format!("(select {given} $c $d)"),
                format!("(select {opposite} $d $c)"),
            ),
        ]);
    }
    assert!(facts.len() > 60, "{}", facts.len());
    for (pattern, replacement) in facts {
        passes(
            toymin(),
            &format!("rewrite fact\n {pattern}\n {replacement}"),
        );
    }
    // An operation that does not commute, and a comparison that is only close.
    for (pattern, replacement) in [
        ("(sub $a $b)", "(sub $b $a)"),
        ("(ltu $a $b)", "(leu $b $a)"),
        ("(ltu $a $b)", "(xor (gtu $a $b) 1)"),
    ] {
        let rule = format!("rewrite wrong\n {pattern}\n {replacement}");
        fails(toymin(), &rule, "instead of");
    }
}

/// Dividing by 0 is undefined although `select` does not choose the quotient.
#[test]
fn divisions_that_nobody_uses() {
    let or1k = || (isa_or1k::machine(), isa_or1k::abi::abi());
    // The pattern divides too, so its behavior is undefined for `$b` = 0. A rule
    // may do anything there.
    passes(
        or1k(),
        "select right\n (select (eq $b 0) -1 (divs $a $b))\n DIV rd=$dst ra=$a rb=$b",
    );
    // Here the pattern is defined for every `$b`.
    fails(
        or1k(),
        "select wrong\n (add $a $b)\n DIV rd=$t ra=$a rb=$b\n ADD rd=$dst ra=$a rb=$b",
        "the divisor in rB is 0",
    );
    let wrong =
        "rewrite wrong\n (add $a $b)\n (add $a (select (eq $b 0) 0 (add $b (and 0 (divu $a $b)))))";
    fails(or1k(), wrong, "for ");
}

/// The specifications describe a load into a register that never changes as no
/// load at all. But RISC-V's manual says that it "must still raise any exceptions
/// and cause any other side effects".
#[test]
fn loads_that_a_specification_leaves_out() {
    let riscv = || (isa_riscv::machine(), isa_riscv::abi::ilp32());
    let toymixed = || (toy_isas::toymixed::machine(), toy_isas::toymixed::abi());
    let refused = "leaves the access out";
    // Alone, and before a correct load.
    let add = |extra: &str, add: &str| format!("select add\n (add $a $b)\n {extra}\n {add}");
    let load = |extra: &str, load: &str| format!("select load\n (load32 $a)\n {extra}\n {load}");
    for offset in [0, 1] {
        let extra = format!("LW rd=zero rs1=$a offset={offset}");
        fails(riscv(), &add(&extra, "ADD rd=$dst rs1=$a rs2=$b"), refused);
        fails(
            riscv(),
            &load(&extra, "LW rd=$dst rs1=$a offset=0"),
            refused,
        );
    }
    for extra in ["LD_RM_ZERO rs1=$a rd=r0", "LD_RM_ZERO rs1=$a rd=r1"] {
        fails(lanai(), &add(extra, "ADD_R rs1=$a rs2=$b rd=$dst"), refused);
        fails(lanai(), &load(extra, "LD_RM_ZERO rs1=$a rd=$dst"), refused);
    }
    let extra = "LW rd=r0 imm=0 rs1=$a";
    fails(
        toymixed(),
        &add(extra, "ADD rd=$dst rs1=$a rs2=$b"),
        refused,
    );
    fails(toymixed(), &load(extra, "LW rd=$dst imm=0 rs1=$a"), refused);

    // A load counts, although nobody uses its value or the next instruction
    // overwrites it. What only writes such a register still does nothing.
    let extra = "LB rd=$t rs1=$a offset=0";
    fails(
        riscv(),
        &add(extra, "ADD rd=$dst rs1=$a rs2=$b"),
        "unmapped",
    );
    fails(riscv(), &load(extra, "LW rd=$dst rs1=$a offset=0"), "load");
    passes(
        riscv(),
        &add("ADD rd=zero rs1=$a rs2=$b", "ADD rd=$dst rs1=$a rs2=$b"),
    );
}

/// The compiler can choose the register for which this instruction does not load.
/// The rule check cannot see that, because the rule does not name it.
#[test]
fn loads_that_some_registers_leave_out() {
    let (mut machine, abi) = toymin();
    let effects = &mut instruction(&mut machine, "lw").effects;
    let [Effect::WriteRegister { guard, .. }] = &mut effects[..] else {
        panic!("{effects:?}");
    };
    *guard = not_expr(equal(number_of("rd"), constant(3, 4)));
    let rule = |rd: &str| format!("select load\n (load32 $a)\n LW rd={rd} imm=0 ra=$a");
    passes(toymin(), &rule("$dst"));
    let answer = answer((machine, abi), &rule("$a -> $dst"));
    let Ok(Answer::Unsupported(reason)) = &answer else {
        panic!("{answer:?}");
    };
    assert!(reason.contains("leaves the access out"), "{reason}");
}

/// Random inputs answer first, but never say that a rule is right.
#[test]
fn random_inputs_come_first() {
    let answer = |text: &str, limit| {
        let has_numbers = text.contains("0x");
        toymin().with(|model| {
            let set = RuleSet::parse(model, text).unwrap();
            let rule = &set.rules[0];
            let tested = test(model, rule, RUNS);
            // The inputs are the same ones every time.
            assert_eq!(tested, test(model, rule, RUNS));
            let hurried = test_within(model, rule, About::Rule, RUNS, Duration::ZERO);
            // Without time, none of its tests is finished.
            let late = |part| Notice::NotFinished {
                part,
                passed: 0,
                skipped: 0,
            };
            let parts = [Part::NearItsNumbers, Part::Others];
            let none = Inputs {
                notices: if has_numbers {
                    parts.map(late).into()
                } else {
                    vec![]
                },
                ..Default::default()
            };
            assert_eq!(hurried, Err(Failure::Timeout(none)));
            let decision = decide(model, rule, None, limit).unwrap();
            // The second is over early on a busy computer.
            if let Ok(_) | Err(Failure::Example(_)) = decision.tested {
                assert_eq!(decision.tested, tested);
            }
            (tested, decision.answer)
        })
    };

    // Without time for the solver, there is an answer only if the rule is wrong.
    let wrong = "select wrong\n (sub $a $b)\n ADD rd=$dst ra=$a rb=$b";
    let (tested, decided) = answer(wrong, Duration::ZERO);
    let Err(Failure::Example(example)) = tested else {
        panic!("{tested:?}");
    };
    assert_eq!(decided, Answer::Wrong(example));
    let passed = Ok(Inputs {
        passed: RUNS,
        ..Default::default()
    });
    let right = "select right\n (add $a $b)\n ADD rd=$dst ra=$a rb=$b";
    let (tested, decided) = answer(right, Duration::ZERO);
    assert_eq!(tested, passed);
    assert!(matches!(decided, Answer::Unknown(_)), "{decided:?}");
    assert_eq!(answer(right, LIMIT), (passed.clone(), Answer::Proved));

    // Random inputs find a mistake at a number of the rule, and next to one. They
    // miss it further away, and the solver does not.
    let rare = |value: &str| {
        format!("rewrite rare\n (add $a $b)\n (select (eq {value} 0x12345678) 0 (add $a $b))")
    };
    for (value, wrong) in [("$a", "$a = 0x12345678"), ("(add $a 1)", "$a = 0x12345677")] {
        let (tested, decided) = answer(&rare(value), Duration::ZERO);
        assert!(matches!(tested, Err(Failure::Example(_))), "{tested:?}");
        is_wrong(Ok(decided), &[wrong]);
    }
    let (tested, decided) = answer(&rare("(add $a 0x1000)"), LIMIT);
    // Once for the numbers of the rule, and once without them.
    assert_eq!(tested.map(|inputs| inputs.passed), Ok(2 * RUNS));
    is_wrong(Ok(decided), &["$a = 0x12344678"]);
}

/// What must stop all work, because the tester or the prover has a mistake.
#[test]
fn contradictions() {
    let inputs = Inputs::default;
    let passed = Ok(inputs());
    let example = Err(Failure::Example("example".into()));
    let never_applied = Err(Failure::NeverApplied(inputs()));
    let nearly_all_skipped = Err(Failure::NearlyAllSkipped(inputs()));
    let error = Err(Failure::Error("stuck".into()));
    let proved = Ok(Answer::Proved);
    let wrong = Ok(Answer::Wrong("example".into()));
    let unknown = Ok(Answer::Unknown("time".into()));
    let never = Err(NEVER.to_owned());

    for (tested, answer) in [
        (&example, &proved),
        (&error, &proved),
        (&example, &never),
        (&passed, &never),
        (&nearly_all_skipped, &never),
    ] {
        let found = contradiction(tested, answer);
        assert!(found.is_some(), "{tested:?} {answer:?}");
    }
    // Random inputs can miss a mistake, and the solver can be too slow.
    for (tested, answer) in [
        (&passed, &proved),
        (&never_applied, &proved),
        (&nearly_all_skipped, &proved),
        (&nearly_all_skipped, &wrong),
        (&passed, &wrong),
        (&passed, &unknown),
        (&example, &wrong),
        (&example, &unknown),
        (&never_applied, &never),
    ] {
        assert_eq!(contradiction(tested, answer), None);
    }
}

/// The same for the question about the stack pointer: it must be an error, and not count as
/// "no".
#[test]
fn a_contradiction_about_the_stack_pointer_is_an_error() {
    let (machine, abi) = toymin();
    let mut model = TargetModel::derive(&machine, &abi).unwrap();
    let text = "select moved\n (add sp #c) -> sp\n ADDI rd=sp ra=sp imm=c\n \
                ADDI rd=sp ra=sp imm=0";
    let set = RuleSet::parse(&model, text).unwrap();
    let ask = |model: &TargetModel| prover::stack_pointer(model, &set.rules[0], None, LIMIT);
    let answer = ask(&model);
    assert!(
        matches!(answer, Ok(Some((Answer::Proved, _)))),
        "{answer:?}"
    );

    let broken = with_a_broken("addi");
    model.machine = &broken;
    let error = ask(&model).unwrap_err();
    assert!(prover::is_contradiction(&error), "{error}");
}

/// toymin with an instruction that nobody can run, because it adds different widths. In a
/// finished model, only the evaluator uses it. The solver still has the first machine.
fn with_a_broken(name: &str) -> Machine {
    let (mut machine, _) = toymin();
    let sum = add(constant(0, 16), constant(0, 32));
    instruction(&mut machine, name).effects =
        vec![Effect::write_register(register_field("rd"), sum)];
    machine
}

/// The solver has an example against this rule, but the evaluator cannot run it. So nobody
/// knows whether the rule is wrong, and the two do not contradict each other (Q240).
#[test]
fn an_example_that_cannot_run_is_no_answer() {
    let (machine, abi) = toymin();
    let mut model = TargetModel::derive(&machine, &abi).unwrap();
    let set = RuleSet::parse(&model, "select sum\n (add $a $b)\n SUB rd=$dst ra=$a rb=$b").unwrap();
    let ask = |model: &TargetModel| solve(model, &set.rules[0], About::Rule, LIMIT);
    is_wrong(ask(&model), &["instead of"]);

    let broken = with_a_broken("sub");
    model.machine = &broken;
    let error = ask(&model).unwrap_err();
    assert!(error.contains("cannot run a counterexample"), "{error}");
    assert!(!prover::is_contradiction(&error), "{error}");
}
