//! `combine` rules: what the check, the random tester and the prover say about them, and
//! that everything about the compiler refuses them. `rewrite` rules have the same claim, so
//! each rule here also gets both kinds, which must have the same answers.
mod common;

use std::{fs, mem::discriminant, time::Duration};

use model::TargetModel;
use prover::{Answer, NEVER, Times, solve_with};
use rules::{
    Action, Rule, RuleSet,
    cases::KnownCases,
    compiler::Compiler,
    test::{About, Failure},
    work_list::{NoList, WorkList, cycles, never_made},
};

use common::{Both, LIMIT, RUNS, Target, all, both, hand_written::rule_file, marked, toymin};

const RIGHT: &str = include_str!("combine/right.rules");
const WRONG: &str = include_str!("combine/wrong.rules");

/// The two sides differ for 1 of 2^32 numbers, so random inputs do not find it.
const RARE: &str = "rare";

/// Both kinds of a rule file that has only operations.
fn kinds(model: &TargetModel, text: &str) -> Vec<[Rule; 2]> {
    let read = |text: &str| RuleSet::parse(model, text).unwrap().rules;
    let combines = read(text);
    assert!(!combines.is_empty());
    let both = combines.into_iter().map(|combine| {
        let rewrite = combine.text(model).replacen("combine", "rewrite", 1);
        let [rewrite] = <[Rule; 1]>::try_from(read(&rewrite)).unwrap();
        [combine, rewrite]
    });
    both.collect()
}

/// The answers about a `combine`, after comparing them with those about the same `rewrite`.
/// `limit` is for the solver and each kind.
fn same_answers(model: &TargetModel, [combine, rewrite]: &[Rule; 2], limit: Duration) -> Both {
    let ask = |rule| {
        both(model, rule, RUNS, limit).unwrap_or_else(|contradiction| {
            panic!("stop and tell the designer, see docs/prover.md:\n{contradiction}")
        })
    };
    let [ours, theirs] = [ask(combine), ask(rewrite)];
    let name = &combine.name;
    // The random inputs do not depend on the kind.
    assert_eq!(ours.tested, theirs.tested, "{name}");
    let is_same = match (&ours.proved, &theirs.proved) {
        (Ok(ours), Ok(theirs)) => discriminant(ours) == discriminant(theirs),
        (ours, theirs) => ours == theirs,
    };
    assert!(is_same, "{name}: {:?} and {:?}", ours.proved, theirs.proved);
    println!("{name}: {:?} and {:?}", ours.times, theirs.times);
    ours
}

#[test]
fn right_rules_are_proved() {
    toymin().with(|model| {
        for rule in kinds(model, RIGHT) {
            let Both {
                tested,
                proved,
                stack_pointer,
                ..
            } = same_answers(model, &rule, LIMIT);
            let name = &rule[0].name;
            assert!(tested.is_ok(), "{name}: {tested:?}");
            assert_eq!(proved, Ok(Answer::Proved), "{name}");
            // The result is no register yet.
            assert_eq!(stack_pointer, None, "{name}");
        }
    });
}

#[test]
fn wrong_rules_have_an_example() {
    toymin().with(|model| {
        for rule in kinds(model, WRONG) {
            let Both { tested, proved, .. } = same_answers(model, &rule, LIMIT);
            let name = &*rule[0].name;
            assert!(matches!(proved, Ok(Answer::Wrong(_))), "{name}: {proved:?}");
            let is_found = matches!(tested, Err(Failure::Example(_)));
            assert_eq!(is_found, name != RARE, "{name}: {tested:?}");
        }
    });
}

/// Also on ISAs that refuse some addresses. The check refuses none of these rules.
#[test]
fn hand_written_rewrites_have_the_same_answers() {
    // Each proof takes below a second.
    let limit = Duration::from_secs(10);
    for isa in all() {
        isa.with(|model| {
            let name = &model.machine.name;
            let text = fs::read_to_string(rule_file(name)).unwrap();
            let mut rules = RuleSet::parse(model, &text).unwrap().rules;
            rules.retain(|rule| matches!(rule.action, Action::Rewrite(_)));
            assert!(!rules.is_empty(), "{name}");
            for rule in rules {
                let text = rule.text(model).replacen("rewrite", "combine", 1);
                for rule in kinds(model, &text) {
                    let Both { proved, .. } = same_answers(model, &rule, limit);
                    match (&**name, &*rule[0].name) {
                        // Nobody has proved this one.
                        ("or1k", "clmul") => {
                            assert!(matches!(proved, Ok(Answer::Unknown(_))), "{proved:?}")
                        }
                        (_, rule) => assert_eq!(proved, Ok(Answer::Proved), "{name}: {rule}"),
                    }
                }
            }
        });
    }
}

/// A sum of two powers of 2, for which the solver needs very long.
const SUM_OF_POWERS: &str = "combine sum_of_powers
  (add (shl $a #c) (shl $a #d))
  if c >= 0 && c < 32 && d >= 0 && d < 32
  (mul $a #((1 << c) + (1 << d)))";

fn solve_one(text: &str, limit: Duration) -> (Result<Answer, String>, Times) {
    toymin().with(|model| {
        let rule = &RuleSet::parse(model, text).unwrap().rules[0];
        let answer = solve_with(model, rule, About::Rule, None, limit);
        answer.map_or_else(
            |error| (Err(error), Times::default()),
            |(answer, times)| (Ok(answer), times),
        )
    })
}

/// The check only counts the loads and stores. That the replacement has the same one, with its
/// width and address, is for the random tester and the prover.
#[test]
fn another_access_is_wrong() {
    toymin().with(|model| {
        for rule in [
            // The address is aligned. So in one of these two, depending on the byte order, the
            // value and the behavior are right, and only the access is wrong.
            "(load8u (and $a -4))\n (and (load32 (and $a -4)) 255)",
            "(load8u (and $a -4))\n (shru (load32 (and $a -4)) 24)",
            // Wider and narrower loads.
            "(load8u $a)\n (and (load32 $a) 255)",
            "(load8u $a)\n (shru (load32 $a) 24)",
            "(load8u $a)\n (and (load16u $a) 255)",
            "(load8u $a)\n (shru (load16u $a) 8)",
            "(load16u $a)\n (load8u $a)",
            "(load32 $a)\n (load16u $a)",
            "(load32 $a)\n (load8u $a)",
            // Another address, also if the program loads from it only sometimes.
            "(load32 $a)\n (load32 (add $a 4))",
            "(load8u $a)\n (load8u (add $a 1))",
            "(load8u $a)\n (load8u (and $a -2))",
            // The value does not depend on the load.
            "(load8u (sub $a $a))\n (load8u (add (sub $a $a) 1))",
            // Stores.
            "(store32 $a $b)\n (store16 $a $b)",
            "(store32 $a $b)\n (store8 $a $b)",
            "(store16 $a $b)\n (store8 $a $b)",
            "(store8 $a $b)\n (store16 $a $b)",
            "(store8 $a $b)\n (store32 $a $b)",
            "(store32 $a $b)\n (store32 (add $a 4) $b)",
            "(store8 $a $b)\n (store8 (add $a 1) $b)",
        ] {
            for rule in kinds(model, &format!("combine rule\n {rule}")) {
                let Both { tested, proved, .. } = same_answers(model, &rule, LIMIT);
                let text = rule[0].text(model);
                assert!(matches!(proved, Ok(Answer::Wrong(_))), "{text}: {proved:?}");
                assert!(
                    matches!(tested, Err(Failure::Example(_))),
                    "{text}: {tested:?}"
                );
            }
        }
    });
}

#[test]
fn a_timeout_is_no_answer() {
    let (answer, times) = solve_one(SUM_OF_POWERS, Duration::from_millis(100));
    assert!(matches!(answer, Ok(Answer::Unknown(_))), "{answer:?}");
    assert!(times.bits.is_some());
}

/// Bits have no answer for this one after 2 seconds.
#[test]
fn whole_numbers_get_what_bits_leave_open() {
    let rule = |replacement: &str| format!("combine rule\n (divu $a $b)\n ({replacement})");
    let right = rule("divu (sub $a (remu $a $b)) $b");
    let (answer, times) = solve_one(&right, Duration::from_secs(2));
    assert_eq!(answer, Ok(Answer::Proved));
    assert!(times.whole_numbers.is_some());
    let wrong = rule("divu (add $a (remu $a $b)) $b");
    let (answer, _) = solve_one(&wrong, Duration::from_secs(20));
    assert!(matches!(answer, Ok(Answer::Wrong(_))), "{answer:?}");
}

#[test]
fn a_rule_that_never_applies_is_no_proof() {
    let never = "combine never\n (mul $a #c)\n if c < 0 && c > 0\n $a";
    assert_eq!(solve_one(never, LIMIT).0, Err(NEVER.into()));
}

/// The error of a rule on toymin, without the line and the name.
fn refusal(text: &str) -> String {
    toymin().with(|model| {
        let error = RuleSet::parse(model, text).expect_err(text);
        error.replace("line 1: rule: ", "")
    })
}

#[test]
fn the_check_says_what_is_not_allowed() {
    let fixed = "a `combine` rule cannot use `r14`";
    let symbol = "a `combine` rule cannot use the symbol `@s`";
    let copy = "a `combine` rule cannot use `copy`";
    let value = "the pattern of a `combine` rule cannot have `value`";
    let load = "a load must be the outermost operation of the pattern";
    let access = "must have the same load or store as the pattern, once";
    let branch = "a branch must be the outermost operation on both sides";
    for (rule, reason) in [
        ("(add sp #c)\n (add sp #(c + 0))", fixed),
        ("(sub $a $a)\n (sub sp sp)", fixed),
        ("(add r0 $a)\n $a", "a `combine` rule cannot use `r0`"),
        ("(add $a @s)\n (add $a @s)", symbol),
        ("(value @s)\n (add @s 0)", value),
        ("(copy $a)\n $a", copy),
        ("(or $a $a)\n (copy $a)", copy),
        ("(value #c)\n (add #c 0)", value),
        ("(add $a (value #c))\n (add $a #c)", value),
        ("(and (load32 $a) 255)\n (load8u $a)", load),
        ("(sext8 (load8u $a))\n (load8s $a)", load),
        ("(store32 $a (load32 $a))\n (store32 $a (load32 $a))", load),
        (
            "(branch (eq (load32 $a) 0) @l)\n (branch (eq (load32 $a) 0) @l)",
            load,
        ),
        // Also in the address of another load.
        ("(load32 (load32 $a))\n (load32 (load32 $a))", load),
        (
            "(load32 (add (load32 $a) (load32 $b)))\n (load32 (add (load32 $b) (load32 $a)))",
            load,
        ),
        (
            "(load32 (and (load8u $a) 255))\n (load32 (load8u $a))",
            load,
        ),
        // More than one access, another one, or none.
        ("(load32 $a)\n (and (load32 $a) (load32 $a))", access),
        ("(load32 $a)\n (sub $a $a)", access),
        ("(sub $a $a)\n (sub (load32 $a) (load32 $a))", access),
        ("(and $a 0)\n (and (load32 $a) 0)", access),
        ("(store32 $a $b)\n (store32 $a (or $b (load32 $a)))", access),
        (
            "(branch (eq $a $b) @l)\n (branch (eq (load32 $a) $b) @l)",
            access,
        ),
        ("(store32 $a $b)\n (load32 $a)", access),
        ("(store32 $a $b)\n (sub $a $b)", access),
        ("(branch (eq $a $b) @l)\n (sub $a $b)", branch),
        ("(sub $a $b)\n (branch (eq $a $b) @l)", branch),
        ("(branch (eq $a $b) @l)\n (store32 $a $b)", branch),
        // As for `rewrite`.
        (
            "(add $a $b) -> sp\n (add $b $a)",
            "a combine cannot choose a register",
        ),
        (
            "(add $a $b)\n (add $a $x)",
            "the pattern has no register `x`",
        ),
        (
            "(add $a $b)\n (add $a #c)",
            "the pattern has no constant `c`",
        ),
        (
            "(add $a $b)\n if c > 0\n (add $b $a)",
            "the pattern has no constant `c`",
        ),
        (
            "(branch (eq $a $b) @l)\n (branch (eq $b $a) @m)",
            "the pattern has no label `m`",
        ),
        (
            "(add $a $b)\n (add $b $a)\n (add $b $a)",
            "expected one replacement",
        ),
        ("(add $a $b)", "expected one replacement"),
        ("$a\n $a", "a pattern must be an operation"),
        // Instructions are for `select`.
        (
            "(add $a $b)\n ADD rd=$dst ra=$a rb=$b",
            "the ABI has no register `ADD`",
        ),
    ] {
        let error = refusal(&format!("combine rule\n {rule}"));
        assert!(error.contains(reason), "{rule}: {error}");
    }
    let unknown = refusal("improve rule\n (add $a $b)\n (add $b $a)");
    assert!(
        unknown.contains("`improve` is not `select`, `rewrite` or `combine`"),
        "{unknown}"
    );
    let missing = refusal("combine\n (add $a $b)\n (add $b $a)");
    assert!(
        missing.contains("`select NAME`, `rewrite NAME` or `combine NAME`"),
        "{missing}"
    );
}

const SELECT: &str = "select rule\n  (add $a $b)\n  ADD rd=$dst ra=$a rb=$b\n";
const COMBINE: &str = "combine rule\n  (mul $a 5)\n  (add (shl $a 2) $a)\n";

#[test]
fn no_two_rules_have_the_same_name() {
    let rewrite = COMBINE.replace("combine", "rewrite");
    for (first, second) in [
        (COMBINE, SELECT),
        (SELECT, COMBINE),
        (&*rewrite, COMBINE),
        (COMBINE, COMBINE),
    ] {
        let error = refusal(&format!("{first}{second}"));
        assert!(error.contains("two rules are named rule"), "{error}");
    }
}

/// Nothing about the compiler may take one for a rule without instructions that costs
/// nothing. All other rules are the complete ones of the ISA.
#[test]
fn everything_about_the_compiler_refuses_them() {
    toymin().with(|model| {
        let text = fs::read_to_string(rule_file("toymin")).unwrap();
        let combines = [
            COMBINE.replace("rule", "first"),
            COMBINE.replace("rule", "second"),
        ];
        let both = marked(model, &format!("{}\n{text}\n{}", combines[0], combines[1]));
        let error = "`combine` rules are not allowed here: first, second";
        assert_eq!(both.by_priority(model).unwrap_err(), error);
        assert_eq!(Compiler::new(model, &both).err().unwrap(), error);
        assert_eq!(WorkList::new(model, &both).unwrap_err(), error);
        let refused = Err(NoList::Refused(error.into()));
        assert_eq!(WorkList::decided(model, &both).map(|_| ()), refused);
        assert_eq!(cycles(&KnownCases::new(model), &both).map(|_| ()), refused);
        assert_eq!(both.only_required(model).unwrap_err(), error);
        let cost = both.rules[0].cost(model).unwrap_err();
        assert_eq!(cost, "`combine` rules are not allowed here: first");

        // Without them, the rules are the same as if nobody had written them.
        let (rules, left) = both.split_combines();
        let names: Vec<_> = left.iter().map(|rule| &*rule.name).collect();
        assert_eq!(names, ["first", "second"]);
        assert_eq!(rules, marked(model, &text));
        assert!(rules.by_priority(model).is_ok());
    });
}

#[test]
fn text_and_reading_are_opposites() {
    toymin().with(|model| {
        let text = format!("{COMBINE}\n{}", SELECT.replace("rule", "other"));
        let parts = RuleSet::split(model, &text).unwrap();
        let [(combine, rule), (_, other)] = &parts[..] else {
            panic!("{parts:?}");
        };
        assert_eq!(*combine, COMBINE.trim_end());
        assert_eq!(rule.text(model), COMBINE);
        assert!(matches!(rule.action, Action::Combine(_)));
        assert!(matches!(other.action, Action::Select(_)));
    });
}

/// An operation that no rule covers for any registers is replaced before `combine` rules
/// apply. So none may make one, and one that looks for it has no effect.
#[test]
fn replaced_operations() {
    toymin().with(|model| {
        let check = |text: &str| {
            let (rules, combines) = RuleSet::parse(model, text).unwrap().split_combines();
            rules.check_combines(&combines)
        };
        // The list has the same warnings. Nothing here asks the solver for them.
        let warnings = |text: &str| {
            let rules = RuleSet::parse(model, text).unwrap();
            let warnings = never_made(rules.rules.iter()).into_iter();
            warnings.map(|w| w.to_string()).collect::<Vec<_>>()
        };
        let refused = |rule: &str, operation: &str| {
            format!(
                "the rule `{rule}`: its replacement has `{operation}`, which no selection rule \
                 covers for any registers"
            )
        };
        const PRODUCT: &str = "combine product\n (add (shl $a 2) $a)\n (mul $a 5)\n\n";
        const SUM: &str = "combine sum\n (mul $a 5)\n (add (shl $a 2) $a)\n\n";
        assert_eq!(check(PRODUCT).unwrap_err(), refused("product", "mul"));
        assert_eq!(check(SUM), Ok(()));
        let sum = "the rule `sum`: it is never used: LLVM replaces `mul` with other operations \
                   or a library call, because no `select` or `rewrite` rule covers \
                   `(mul $a $b)` for any registers. With such a rule, this one can have an \
                   effect";
        assert_eq!(warnings(SUM), [sum]);
        // Both sides are looked at, also inside, and every rule is named.
        let inside = PRODUCT
            .replace("product", "inside")
            .replace("(mul $a 5)", "(add 0 (mul $a 5))");
        let both = format!(
            "{}\n{}",
            refused("product", "mul"),
            refused("inside", "mul")
        );
        assert_eq!(check(&format!("{PRODUCT}{SUM}{inside}")).unwrap_err(), both);

        // These cover it only for some operands.
        for some in [
            "rewrite some\n (mul $a 5)\n (add (shl $a 2) $a)\n\n",
            "rewrite some\n (mul $a #c)\n if c == 5\n (add (shl $a 2) $a)\n\n",
            "rewrite some\n (add (mul $a $b) $c)\n (add $c $a)\n\n",
        ] {
            assert!(check(&format!("{some}{PRODUCT}")).is_err(), "{some}");
            // They have no effect either, whatever kind of rule it is.
            let same = sum.replace("sum", "some");
            assert_eq!(warnings(&format!("{some}{SUM}")), [&*same, sum], "{some}");
        }
        // One that is right for any registers is enough, also a `rewrite`. Only its form
        // matters here.
        let any = "rewrite any\n (mul $a $b)\n (add $a $b)\n\n";
        let all = format!("{any}{PRODUCT}{SUM}");
        assert_eq!(check(&all), Ok(()));
        assert_eq!(warnings(&all), [""; 0]);
        // LLVM never replaces these.
        let usual = "combine usual\n (add $a $a)\n (shl $a 1)\n\n";
        assert_eq!(check(usual), Ok(()));
        assert_eq!(warnings(usual), [""; 0]);
    });
}

/// Which rules are for something that no program has, whatever kind of rule it is. Only the
/// form of these rules matters, so most are wrong.
#[test]
fn rules_without_their_pattern() {
    let ten = "rewrite ten\n (mul $a 10)\n (shl (mul $a 5) 1)";
    let five = "rewrite five\n (mul $a 5)\n (add (shl $a 2) $a)";
    let any = "rewrite any\n (mul $a $b)\n (add $a $b)";
    let product = "rewrite product\n (add $a (shl $a 2))\n (mul $a 5)";
    let clmul = "rewrite clmul\n (clmul $a $b)\n (xor $a $b)";
    let looks = "combine looks\n (add (clmul $a $b) $c)\n (add $a $b)";
    let makes = "combine makes\n (add $a (add $b $b))\n (add $a (clmul $b 2))";
    let makes_late = "rewrite makes_late\n (add $a (add $b $b))\n (add $a (clmul $b 2))";
    toymin().with(|model| {
        for (rules, unused) in [
            // The place of the rules makes no difference.
            (&[five][..], &["five"][..]),
            (&[five, any], &[]),
            (&[any, five], &[]),
            // Each of these makes what the other one is for, but nothing makes the first.
            (&[ten], &["ten"]),
            (&[ten, five], &["ten", "five"]),
            (&[ten, five, product], &[]),
            // A condition, a number, and the same register twice are not enough.
            (&["rewrite some\n (mul $a $a)\n $a"], &["some"]),
            (
                &["rewrite some\n (divu $a #c)\n if c == 8\n (shru $a 3)"],
                &["some"],
            ),
            (&["rewrite some\n (ctlz 5)\n 29"], &["some"]),
            // LLVM leaves all of these to the rules.
            (&["rewrite usual\n (shl $a 1)\n (add $a $a)"], &[]),
            (&["rewrite usual\n (ltu $a 1)\n (eq $a 0)"], &[]),
            (&["rewrite usual\n (sext8 (sext8 $a))\n (sext8 $a)"], &[]),
            (
                &["rewrite usual\n (select (ne $a 0) $b $c)\n (select (eq $a 0) $c $b)"],
                &[],
            ),
            // LLVM never makes `clmul`, also with a rule for it. `combine` rules apply first,
            // so no `rewrite` makes anything for them.
            (&[clmul], &["clmul"]),
            (&[clmul, looks], &["clmul", "looks"]),
            (&[clmul, looks, makes], &[]),
            (&[clmul, looks, makes_late], &["looks"]),
        ] {
            let text = rules.join("\n\n");
            let set = RuleSet::parse(model, &text).unwrap();
            let found = never_made(set.rules.iter()).into_iter();
            let found: Vec<_> = found.map(|warning| warning.rule).collect();
            assert_eq!(found, unused, "{text}");

            // The list has them too.
            let (selecting, combines) = set.split_combines();
            let list = WorkList::with_combines(model, &selecting, &combines).unwrap();
            let is_named = |name: &&str| list.warnings.iter().any(|w| w.rule == **name);
            assert!(unused.iter().all(|name| is_named(name)), "{text}");
        }
        // LLVM replaces nothing by others here, because it only makes this one if it is legal.
        let average = "rewrite average\n (avgflooru $a 0)\n (shru $a 1)";
        let set = RuleSet::parse(model, average).unwrap();
        let text = &never_made(set.rules.iter())[0].text;
        assert!(
            text.starts_with("it is never used: LLVM does not use `avgflooru`, because no"),
            "{text}"
        );
    });
}
