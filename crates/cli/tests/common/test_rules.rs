//! Rules that `scripts/e2e.sh ISA mc` adds to one compiler, for tests that the
//! hand-written rules are not enough for.
use std::time::Duration;

use model::TargetModel;
use rand::{RngExt, SeedableRng, rngs::StdRng};
use rules::{
    Action, Operand, Rule, RuleSet,
    number::{Constants, Number, NumberOperator::*},
};

use crate::random_number::{OPERATORS, binary, random_number};

/// The ISA of this compiler. One is enough, because `Rules.cpp` calculates in the same
/// way for all. This one has short branches, and immediate operands that can show a part
/// of a result.
pub const ISA: &str = "toyshort";
pub const FORWARD: &str = "branch_eq_constant";
pub const OPPOSITE: &str = "branch_ne_constant";
/// Like [`OPPOSITE`], but only for 0.
pub const CONDITIONAL: &str = "test_branch_ne_zero";
/// Needs a register for the address, where the usual rule needs none.
pub const THROUGH_REGISTER: &str = "test_store_through_register";
/// A store that loads its offset from a word near the code. A better rule always comes
/// first, so LLVM uses it only if a test asks for it.
pub const FROM_WORD: &str = "test_store_from_word";

/// Stores to the stack with so many new values at the same time, only for offsets that no
/// program has. The compiler has places for three, so the second one cannot always work.
pub const WITH_THREE: &str = "test_store_with_three";
pub const WITH_FOUR: &str = "test_store_with_four";
/// The smallest offset for these.
pub const FAR: i64 = 1 << 20;

/// Its name ends like a purpose in a mark.
pub const LIKE_A_PURPOSE: &str = "test_branch_plain.copy";

/// Branches after a sum with 80 or 81, which no hand-written rule needs. The `xor` with `$b`
/// on both sides changes nothing. The rules save it, so even the longest one is cheaper
/// than separate instructions. But the opposite of a long one and a jump cost less, so the
/// compiler starts with a long one only if a test prefers it.
///
/// The first two share a pseudo-instruction, but the second one is longer, so it reaches less
/// far. The last two are also opposites, but need an additional register only once, so they
/// have different pseudo-instructions.
const BRANCHES: &str = "
select test_branch_short_eq
  (branch (eq (xor (add $a 80) $b) (xor $b #c)) @l)
  ADDI rd=$a -> $sum imm=80
  CMPI rs=$sum imm=c
  BEQ target=@l

select test_branch_long_ne
  (branch (ne (xor (add $a 80) $b) (xor $b #c)) @l)
  ADDI rd=$a -> $sum imm=80
  CMPI rs=$sum imm=1
  CMPI rs=$sum imm=2
  CMPI rs=$sum imm=c
  BNE target=@l

select test_branch_plain.copy
  (branch (eq (xor (add $a 81) $b) (xor $b #c)) @l)
  ADDI rd=$a -> $sum imm=81
  CMPI rs=$sum imm=c
  BEQ target=@l

select test_branch_register_ne
  (branch (ne (xor (add $a 81) $b) (xor $b #c)) @l)
  ADDI rd=$a -> $sum imm=81
  MOVI rd=$other imm=c
  CMP rs=$sum rb=$other
  BNE target=@l
";

/// Averages of numbers, for a rule that names a value twice. LLVM never makes `avgflooru`, and
/// the pattern of the first one has two operations, so LLVM's legalizer does not count it.
///
/// The compiler reads only a few operations inside each other. In the pattern of the third
/// rule, it reads `$c` and `$e` but not the operands of `$p` and `$q`. So the same value can be
/// an operation at one place, and only a register at the other. `$c` and `$e` can be the same
/// value too. With one name for both, it would be calculated first, and only a register at
/// both places.
const AVERAGES: &str = "
select test_average
  (avgflooru (and $a $b) $c)
  AND rd=$a -> $x rs=$b
  MOV rd=$y rs=$x
  AND rd=$x -> $both rs=$c
  XOR rd=$y -> $one rs=$c
  SRLI rd=$one -> $half shamt=1
  ADD rd=$both -> $dst rs=$half

select test_average_twice
  (avgflooru (and $a $b) $a)
  AND rd=$a -> $x rs=$b
  MOV rd=$y rs=$x
  XOR rd=$y -> $one rs=$a
  SRLI rd=$one -> $half shamt=1
  ADD rd=$x -> $dst rs=$half

rewrite test_average_shift
  (and (sub (shl (avgflooru $p $c) 3) (shl (avgflooru $q $e) 3)) $d)
  (and (shl (sub (avgflooru $p $c) (avgflooru $q $e)) 3) $d)
";

/// The only rule for `abds` with two registers. LLVM never makes `abds`, and the rule is
/// nonsense. It costs no more than an `or` of two registers, so it wins.
const ONLY_INSIDE: &str = "
select test_only_inside
  (or (abds $a $b) (abds $c $d))
  OR rd=$a -> $dst rs=$c
";

/// The only rule for a comparison whose result is a value. It is right, and much slower than it has
/// to be. So the opposite comparison is cheaper by a branch than by this rule and `xor`. The
/// constant only keeps it away from other code: it does not change the sign.
#[allow(dead_code)]
pub const SLOW_SIGN: &str = "test_slow_sign";
const SLOW_SIGNS: &str = "
select test_slow_sign
  (lts (xor $a 345) 0)
  MOV rd=$b rs=$a
  MOV rd=$c rs=$b
  MOV rd=$d rs=$c
  MOV rd=$e rs=$d
  MOV rd=$f rs=$e
  SRLI rd=$f -> $dst shamt=31
";

/// Right, and much slower than comparing with the constant, so it wins only if a test prefers it.
/// This compiler has no rule for the values of the comparisons, which then need branches of their
/// own. Each can need the rule again, until the constant is 200. So `200 + n` needs `2^(n + 1) - 1`
/// branches, but only `n + 1` inside each other.
pub const THROUGH_BRANCHES: &str = "test_branch_through_branches";

/// Writes a small constant to the register of the first argument. So it fits only where the
/// result is there. A test prefers it.
pub const TO_ARGUMENT: &str = "test_constant_to_argument";

/// A constant that the usual rule loads from a word near the code. A rewrite makes a small
/// one of it, which is cheaper. That is wrong, so no program may use it. No rule that is
/// right does this, because toyshort loads a word in one cycle.
pub const REWRITTEN: i64 = 1_234_577;

/// `combine` rules that are right.
pub const RIGHT_COMBINES: &str = "
combine select_to_mask
  (select (ne $c 0) $a $b)
  (xor $b (and (xor $a $b) (sub 0 (ne $c 0))))

; Right, because the result of a shift by 32 or more is undefined. There it gives another
; number than the instructions of the rule `shl`.
combine other_shift
  (xor (shl $a $b) (and $c $d))
  (xor (xor (shl $a (xor $b (shru $b 5))) -1) (xor (and $c $d) -1))

; These two lead back to each other.
combine circle_forth
  (xor $a $b)
  (sub (or $a $b) (and $a $b))

combine circle_back
  (sub (or $a $b) (and $a $b))
  (xor $a $b)

combine difference_for_branch
  (branch (ne (xor $a $b) 0) @l)
  (branch (ne $a $b) @l)

; Right, because toyshort only loads words from addresses that are divisible by 4.
combine aligned_load
  (load32 $a)
  (load32 (shl (shru $a 2) 2))

combine stored_byte
  (store8 $a (and $b 255))
  (store8 $a $b)

combine sign_after_load
  (load16s $a)
  (sext16 (load16u $a))

combine saturating_by_0
  (shlsatu $a 0)
  $a

; Applies to its own result without end, because any value counts as the value plus 0.
combine join_offsets
  (add (add $a #c) #d)
  (add $a #(c + d))

; These exchange operations for others. Which ones are cheaper depends on what else uses the
; values, and on the constants.
combine add_right
  (add (add $a $b) $c)
  (add $a (add $b $c))

; Not for -1: with constants, LLVM's rule `xor_of_and_with_same_reg` leads back from there.
combine distribute
  (and (xor $a #b) $c)
  if b != -1
  (xor (and $a $c) (and #b $c))

; LLVM calculates the shift of a constant.
combine shift_apart
  (shrs (xor $a $b) $c)
  (xor (shrs $a $c) (shrs $b $c))

combine collect
  (xor (and $a $c) (and $b $c))
  (and (xor $a $b) $c)

combine double
  (add (add $a $b) $a)
  (add (shl $a 1) $b)
";

/// Right `combine` rules that one of LLVM's rules undoes, also where they make the program
/// cheaper. In some C programs both take turns up to the limit of steps, which is an error in
/// tests. So the random mixes leave them out. A run accepts no rule that reaches the limit.
const CIRCLES_WITH_LLVM: &str = "
combine growing
  (and $a $b)
  (and (and $a $b) $b)

; LLVM's own rule makes an addition of it again.
combine against_llvm
  (add $a #c)
  if c < 0 && c != -0x80000000
  (sub $a #(0 - c))
";

/// A right `combine` rule that this compiler applies like each final one, without an option.
/// No other test has these constants.
#[allow(dead_code)]
pub const USUAL: &str = "usual_difference";
const USUAL_RULE: &str = "
combine usual_difference
  (sub (or $a 77) (and $a 77))
  (xor $a 77)
";

fn names(rules: &str) -> impl Iterator<Item = &str> {
    let lines = rules.lines();
    lines.filter_map(|line| line.strip_prefix("combine "))
}

/// The names of the right rules that the random mixes use: all except
/// [`CIRCLES_WITH_LLVM`].
#[allow(dead_code)]
pub fn mixed_combines() -> Vec<&'static str> {
    names(RIGHT_COMBINES).chain([USUAL]).collect()
}

/// The names of all right rules that the compiler applies only if an option names them.
#[allow(dead_code)]
pub fn right_combines() -> Vec<&'static str> {
    names(RIGHT_COMBINES)
        .chain(names(CIRCLES_WITH_LLVM))
        .collect()
}

/// `combine` rules that are wrong, so that the result shows where they apply, and with which
/// values.
const WRONG_COMBINES: &str = "
combine wrong_order
  (sub (xor $a $b) $c)
  (add (xor $a $c) $b)

combine wrong_twice
  (add (xor $a $b) $a)
  (sub $a $b)

combine wrong_offset
  (add $a 8)
  (add $a 12)

combine wrong_branch
  (branch (eq $a $b) @l)
  (branch (ltu $a $b) @l)

combine wrong_load
  (load32 (add $a 4))
  (load32 $a)

combine wrong_load8u
  (load8u $a)
  (load8s $a)

combine wrong_load8s
  (load8s $a)
  (load8u $a)

combine wrong_load16u
  (load16u $a)
  (load16s $a)

combine wrong_load16s
  (load16s $a)
  (load16u $a)

combine wrong_store32
  (store32 $a (add $b 8))
  (store32 $a $b)

combine wrong_store16
  (store16 $a (add $b 8))
  (store16 $a $b)

combine wrong_store8
  (store8 $a (add $b 8))
  (store8 $a $b)

combine wrong_base
  (xor (add $a 8) $b)
  (xor $a $b)

combine wrong_select
  (sub (xor $a $b) $c)
  (select (ltu $b $c) $a $b)

combine wrong_sext8
  (sub (xor $a $b) $c)
  (sext8 $a)

combine wrong_mask
  (sub (add $a $b) $c)
  (and (sub $a $c) 255)

; An instruction of toyshort takes one cycle. A load or store contains the addition of its
; address, and `ldpc` needs 4 bytes more than `movi`.
combine cheaper_alone
  (add (or $a $b) 20)
  (sub $a $b)

combine smaller
  (xor $a 1000)
  (xor $a 200)

combine as_large
  (xor $a 201)
  (xor $a 202)

combine larger
  (xor $a 203)
  (xor $a 1000)

combine faster_but_larger
  (sub (xor $a 5) (or $b 6))
  (sub (xor $a 1000) $b)

combine saves_1
  (xor (add (or $a $b) 24) 3)
  (sub (xor $a $b) $a)

combine saves_2
  (xor (add (or $a $b) 24) 3)
  (sub $a $b)

combine saves_2_too
  (xor (add (or $a $b) 24) 3)
  (and $a $b)

combine only_one
  (add (or $a $b) 28)
  (xor $a 1)

combine twice_after
  (add (sub $a $b) 32)
  (add $a $a)

combine load_without_flip
  (load32 (xor $a 4))
  (load32 $a)

combine load_to_sum
  (load16u (xor $a 4))
  (add (load16u $a) 4)

combine gives_value
  (add (or $a $b) 36)
  $a
";

/// Wrong `combine` rules for an `xor` with a constant, which replace it by a number. So the
/// result of a program is the number that the compiler calculates.
const NUMBERS: [(&str, &str); 6] = [
    ("c > 5 && c <= 0x7fffffff", "c + 1"),
    ("c < 0", "c + 0x100000000"),
    // This number needs more than 32 bits.
    ("c + 1 > 0x7fffffff", "c * c"),
    ("(1 << c) != 0", "c - 1"),
    ("(c >> 1) * 2 == c", "~c >> 3"),
    ("zext(c, 8) == 255", "sext(c, 4) * 0x123456789"),
];

/// The names of the rules for [`NUMBERS`] begin with this.
pub const NUMBER: &str = "number_";

/// Rules with conditions on constants inside an operand: pattern, condition and sum. LLVM
/// adds such constants itself, so no program uses these. Each has a last instruction of
/// its own, [`nested_mark`], so that a test sees which one the compiler took.
pub const NESTED: [(&str, &str, &str); 6] = [
    ("(add (add $a #c) #d)", "c == 45", "c + d"),
    ("(add (add $a #c) #d)", "d == 46", "c + d"),
    (
        "(add (add $a #c) #d)",
        "c == 47 && d >= 50 && d <= 60",
        "c + d",
    ),
    // Without this, the names could decide which constant is which.
    ("(add (add $a #d) #c)", "d == 48", "c + d"),
    ("(add #d (add $a #c))", "c == 49", "c + d"),
    (
        "(add (add (add $a #c) #d) #e)",
        "c == 21 && d >= 22 && e == 23",
        "c + d + e",
    ),
];

/// What the last instruction of a rule of [`NESTED`] adds.
pub const fn nested_mark(index: usize) -> i64 {
    index as i64 + 1
}

/// The constants of every calculation.
const NAMES: [&str; 2] = ["c", "d"];

/// What the compiler must say about a rule for some constants, see
/// [`rule_queries`](crate::rule_queries).
#[allow(dead_code)] // Writing the target needs only the rules.
pub struct Query {
    pub rule: String,
    pub values: [i64; 2],
    pub expected: String,
}

fn constant(name: &str) -> Number {
    Number::Constant(name.into())
}

/// Count operators in calculations that actually finish.
fn count(number: &Number, binary: &mut [usize; OPERATORS.len()], unary: &mut [usize; 4]) {
    match number {
        Number::Binary(op, left, right) => {
            binary[OPERATORS.iter().position(|other| other == op).unwrap()] += 1;
            count(left, binary, unary);
            count(right, binary, unary);
        }
        Number::Negate(inner) | Number::Not(inner) | Number::Extend { number: inner, .. } => {
            let index = match number {
                Number::Negate(_) => 0,
                Number::Not(_) => 1,
                Number::Extend { signed: true, .. } => 2,
                Number::Extend { signed: false, .. } => 3,
                _ => unreachable!(),
            };
            unary[index] += 1;
            count(inner, binary, unary);
        }
        Number::Constant(_) | Number::Literal(_) => {}
    }
}

/// Rules with calculations that use every operator, and what is right for them.
///
/// The rules calculate nonsense, so nothing may use them. LLVM never makes their pattern.
fn calculation_rules(model: &TargetModel) -> (Vec<Rule>, Vec<Query>) {
    let templates = RuleSet::parse(
        model,
        "select test_condition\n  (abds (abds $a #c) #d)\n  MOV rd=$dst rs=$a\n\
         select test_operand\n  (abds (abds $a #c) #d)\n  \
         MOVI rd=$part imm=c\n  ADDI rd=$part -> $dst imm=0\n",
    )
    .unwrap();
    let [condition, operand] = &templates.rules[..] else {
        unreachable!()
    };
    let literal = Number::Literal;
    let cases = [
        // XOR and OR differ here, including in the low byte.
        (binary(Xor, constant("c"), constant("c")), Ok(0)),
        (
            binary(
                Subtract,
                binary(Add, literal(i64::MAX), literal(2)),
                literal(1),
            ),
            Ok(i64::MIN),
        ),
        (binary(ShiftRight, literal(-8), literal(2)), Ok(-2)),
        (binary(ShiftLeft, literal(1), literal(64)), Err(())),
        (binary(ShiftRight, literal(1), literal(-1)), Err(())),
    ];
    let with = |values: [i64; 2]| -> Constants {
        let names = NAMES.map(String::from).into_iter();
        names.zip(values).collect()
    };
    for (number, expected) in &cases {
        let result = number.evaluate(&with([3, 0]));
        assert_eq!(result.map_err(|_| ()), *expected);
    }
    let mut rng = StdRng::seed_from_u64(37);
    let random = (0..512).map(|_| {
        let depth = rng.random_range(1..=4);
        let number = random_number(&mut rng, depth, &NAMES);
        // Many shifts only have a result for small numbers.
        let values = [(); 2].map(|()| match rng.random_range(0..4) {
            0 => rng.random::<i32>().into(),
            _ => rng.random_range(0..128),
        });
        (number, values)
    });
    let mut rules = vec![];
    let mut queries = vec![];
    let mut binary_counts = [0; OPERATORS.len()];
    let mut unary_counts = [0; 4];
    let mut no_value = 0;
    let fixed = cases.into_iter().map(|(number, _)| (number, [3, 0]));
    for (index, (number, values)) in fixed.chain(random).enumerate() {
        let result = number.evaluate(&with(values)).ok();
        if result.is_some() {
            count(&number, &mut binary_counts, &mut unary_counts);
        } else {
            no_value += 1;
        }
        let mut add = |rule: Rule, expected: String| {
            queries.push(Query {
                rule: rule.name.clone(),
                values,
                expected,
            });
            rules.push(rule);
        };
        let answer = |applies| if applies { "1" } else { "0" }.to_owned();

        // Test all 64 bits in the condition. With an invalid shift, both comparisons must
        // fail. Any numerical result would pass one of them. Then the calculation is the
        // condition itself, whose value can be more than 1.
        let wanted = || literal(result.unwrap_or(0));
        for (suffix, condition_of_rule, applies) in [
            (
                "equal",
                binary(Equal, number.clone(), wanted()),
                result.is_some(),
            ),
            (
                "different",
                binary(NotEqual, number.clone(), wanted()),
                false,
            ),
            (
                "itself",
                number.clone(),
                result.is_some_and(|result| result != 0),
            ),
        ] {
            let mut rule = condition.clone();
            rule.name = format!("test_calculation_{index}_{suffix}");
            rule.condition = Some(condition_of_rule);
            add(rule, answer(applies));
        }

        // Put seven bits of the result into an immediate, and what is left to 127 into
        // the next one. The c-c term keeps even a constant invalid shift dependent on c.
        let bits = (index % 64) as i64;
        let nothing = binary(Subtract, constant("c"), constant("c"));
        let part = Number::Extend {
            signed: false,
            bits: 7,
            number: binary(
                ShiftRight,
                binary(Add, number.clone(), nothing),
                literal(bits),
            )
            .into(),
        };
        let mut rule = operand.clone();
        rule.name = format!("test_calculation_{index}_operand");
        let Action::Select(steps) = &mut rule.action else {
            unreachable!()
        };
        let numbers = [part.clone(), binary(Subtract, literal(127), part)];
        for (step, number) in steps.iter_mut().zip(numbers) {
            *step
                .operands
                .iter_mut()
                .find(|op| matches!(op, Operand::Number(_)))
                .unwrap() = Operand::Number(number);
        }
        let expected = result.map_or_else(
            || "0".into(),
            |result| {
                let part = (result >> bits) & 127;
                format!("1 {part} {}", 127 - part)
            },
        );
        add(rule, expected);
    }
    for (op, count) in OPERATORS.into_iter().zip(binary_counts) {
        assert!(count >= 20, "{op:?} only finished {count} times");
    }
    for (op, count) in ["negate", "not", "sext", "zext"]
        .into_iter()
        .zip(unary_counts)
    {
        assert!(count >= 20, "{op} only finished {count} times");
    }
    assert!(no_value >= 20, "only {no_value} calculations had no result");
    (rules, queries)
}

/// The hand-written rules.
pub fn base_rules(model: &TargetModel) -> RuleSet {
    RuleSet::parse(
        model,
        include_str!("../../../../tests/unproved-rules/toyshort.rules"),
    )
    .unwrap()
}

/// The `combine` rules that this compiler applies only if the option
/// `-vbtoyshort-test-combines` names them.
pub fn combines(model: &TargetModel) -> Vec<Rule> {
    let numbers = NUMBERS
        .iter()
        .enumerate()
        .map(|(index, (condition, number))| {
            format!("combine {NUMBER}{index}\n  (xor $a #c)\n  if {condition}\n  #({number})\n\n")
        });
    let text = format!(
        "{RIGHT_COMBINES}{CIRCLES_WITH_LLVM}{WRONG_COMBINES}\n{}",
        numbers.collect::<String>()
    );
    proved_combines(model, &text)
}

/// The `combine` rules that this compiler applies always.
#[allow(dead_code)] // Only the target needs them.
pub fn usual_combines(model: &TargetModel) -> Vec<Rule> {
    proved_combines(model, USUAL_RULE)
}

fn proved_combines(model: &TargetModel, text: &str) -> Vec<Rule> {
    let mut set = RuleSet::parse(model, text).unwrap();
    for rule in &set.rules {
        rules::check(model, rule).unwrap_or_else(|error| panic!("{}: {error}", rule.name));
    }
    prover::mark_all(model, &mut set, Duration::from_secs(60)).expect("an answer for every rule");
    set.rules
}

/// All other rules of this compiler, and queries for the calculations.
pub fn all_rules(model: &TargetModel) -> (RuleSet, Vec<Query>) {
    let mut set = base_rules(model);
    let index = set
        .rules
        .iter()
        .position(|rule| rule.name == OPPOSITE)
        .unwrap();
    let mut restricted = set.rules[index].clone();
    restricted.name = CONDITIONAL.into();
    restricted.condition = Some(binary(Equal, constant("c"), Number::Literal(0)));
    // With equal patterns and sizes, the candidate with the condition comes first.
    set.rules.insert(index, restricted);
    let text = format!(
        "select {THROUGH_REGISTER}\n  (store32 (add sp #c) $v)\n  MOVSP rd=$t\n  \
         ADDI rd=$t -> $u imm=c\n  SW rs=$v imm=0 rb=$u\n\
         select {FROM_WORD}\n  (store32 (add $a #c) $v)\n  if c == 64\n  \
         LDPC rd=$t target=pool(c)\n  ADD rd=$t -> $u rs=$a\n  SW rs=$v imm=0 rb=$u\n\
         select {WITH_THREE}\n  (store32 (add sp #c) $v)\n  if c >= {FAR}\n  \
         LDPC rd=$t target=pool(c)\n  MOVSP rd=$x\n  MOVI rd=$y imm=0\n  \
         ADD rd=$t -> $s rs=$x\n  ADD rd=$s -> $u rs=$y\n  SW rs=$v imm=0 rb=$u\n\
         select {WITH_FOUR}\n  (store32 (add sp #c) $v)\n  if c >= {FAR}\n  \
         LDPC rd=$t target=pool(c)\n  MOVSP rd=$x\n  MOVI rd=$y imm=0\n  \
         MOVI rd=$z imm=0\n  ADD rd=$t -> $r rs=$x\n  ADD rd=$r -> $s rs=$y\n  \
         ADD rd=$s -> $u rs=$z\n  SW rs=$v imm=0 rb=$u\n\
         select {TO_ARGUMENT}\n  (value #c) -> r0\n  MOVI rd=r0 imm=c\n\
         rewrite {THROUGH_BRANCHES}\n  (branch (ltu $a #c) @l)\n  \
         if c > 200 && c <= 210\n  \
         (branch (ne (or (ltu $a #(c - 1)) (ltu (add $a -1) #(c - 1))) 0) @l)\n\
         rewrite test_rewritten_constant\n  (value #c)\n  if c == {REWRITTEN}\n  (value 7)\n"
    );
    set.rules.extend(
        RuleSet::parse(
            model,
            &(text + BRANCHES + AVERAGES + ONLY_INSIDE + SLOW_SIGNS),
        )
        .unwrap()
        .rules,
    );
    for (index, (pattern, condition, sum)) in NESTED.into_iter().enumerate() {
        let mark = nested_mark(index);
        let text = format!(
            "select test_nested_{index}\n  {pattern}\n  if {condition}\n  \
             ADDI rd=$a -> $t imm={sum} - {mark}\n  ADDI rd=$t -> $dst imm={mark}\n"
        );
        set.rules
            .extend(RuleSet::parse(model, &text).unwrap().rules);
    }
    let ordered = set.by_priority(model).unwrap();
    let position = |name| ordered.iter().position(|rule| rule.name == name).unwrap();
    assert!(position(CONDITIONAL) < position(OPPOSITE));
    assert!(position("store32_sp_offset") < position(THROUGH_REGISTER));
    assert!(position("store32_offset") < position(FROM_WORD));
    for (c, applies) in [(0, true), (1, false)] {
        let constants = Constants::from([("c".into(), c)]);
        for (name, expected) in [(FORWARD, true), (OPPOSITE, true), (CONDITIONAL, applies)] {
            assert_eq!(
                ordered[position(name)].applies(model, &constants),
                Ok(expected)
            );
        }
    }

    let (calculations, queries) = calculation_rules(model);
    set.rules.extend(calculations);
    for rule in &set.rules {
        rules::check(model, rule).unwrap_or_else(|error| panic!("{}: {error}", rule.name));
    }
    prover::mark_all(model, &mut set, Duration::from_secs(60)).expect("an answer for every rule");
    (set, queries)
}
