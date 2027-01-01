//! Two rules that differ only in the names of their values are the same one.
mod common;

use common::{Target, toymin, toyshort};
use model::TargetModel;
use rules::{Rule, RuleSet};

fn rule(model: &TargetModel, text: &str) -> Rule {
    let rules = RuleSet::parse(model, text).unwrap_or_else(|e| panic!("{text}: {e}"));
    let [rule] = &rules.rules[..] else {
        panic!("one rule: {text}");
    };
    rule.without_names()
}

const DIFFERENCE: &str = "select x\n (sub (sub $a $b) $c)\n SUB rd=$t ra=$a rb=$b\n \
                          SUB rd=$dst ra=$t rb=$c";
const CONSTANT: &str = "select x\n (add (add $a #c) #d)\n if c >= 0 && c + d < 9 && d >= 0\n \
                        ADDI rd=$dst ra=$a imm=c + d";
const SYMBOL: &str = "select x\n (value @s)\n LUI rd=$h imm=reloc(\"%hi\", @s)\n \
                      ADDI rd=$dst ra=$h imm=reloc(\"%lo\", @s)";
const BRANCH: &str = "select x\n (branch (eq $a $b) @l)\n BEQ ra=$a rb=$b target=@l";
const REWRITE: &str = "rewrite x\n (sub $a (add $b #c))\n (sub (sub $a $b) #c)";
const COMBINE: &str = "combine x\n (add (sub $a $b) $b)\n $a";

/// Each has a right side that differs from the first one only in names.
#[test]
fn names_do_not_count() {
    let renamed = [
        (
            DIFFERENCE,
            "select x\n (sub (sub $c $t) $b)\n SUB rd=$a ra=$c rb=$t\n SUB rd=$dst ra=$a rb=$b",
        ),
        (
            CONSTANT,
            "select x\n (add (add $c #d) #c)\n if d >= 0 && d + c < 9 && c >= 0\n \
             ADDI rd=$dst ra=$c imm=d + c",
        ),
        (
            SYMBOL,
            "select x\n (value @h)\n LUI rd=$s imm=reloc(\"%hi\", @h)\n \
             ADDI rd=$dst ra=$s imm=reloc(\"%lo\", @h)",
        ),
        (
            BRANCH,
            "select x\n (branch (eq $b $a) @a)\n BEQ ra=$b rb=$a target=@a",
        ),
        (
            REWRITE,
            "rewrite x\n (sub $b (add $a #a))\n (sub (sub $b $a) #a)",
        ),
        (COMBINE, "combine y\n (add (sub $other $a) $a)\n $other"),
    ];
    toymin().with(|model| {
        for (one, other) in renamed {
            let read = |text| RuleSet::parse(model, text).unwrap();
            assert_ne!(read(one), read(other));
            assert_eq!(rule(model, one), rule(model, other), "{other}");
        }
    });
}

#[test]
fn everything_else_counts() {
    let others = [
        (
            DIFFERENCE,
            &[
                // Another value is used: as an operand, in the other order, and twice.
                ("rb=$c", "rb=$a"),
                ("ra=$a rb=$b", "ra=$b rb=$a"),
                ("ra=$t rb=$c", "ra=$c rb=$t"),
                ("(sub $a $b)", "(sub $b $a)"),
                ("(sub $a $b) $c", "(sub $a $c) $b"),
                ("SUB rd=$t", "ADD rd=$t"),
            ][..],
        ),
        (
            CONSTANT,
            &[
                ("imm=c + d", "imm=d + c"),
                ("imm=c + d", "imm=c"),
                ("imm=c + d", "imm=d"),
                ("< 9", "< 8"),
                ("c >= 0 &&", "d >= 0 &&"),
                (" if c >= 0 && c + d < 9 && d >= 0\n", ""),
            ],
        ),
        (SYMBOL, &[("%lo", "%hi")]),
        (BRANCH, &[("ra=$a rb=$b", "ra=$b rb=$a"), ("BEQ", "BNE")]),
        (
            REWRITE,
            &[
                ("(sub (sub $a $b) #c)", "(sub (sub $b $a) #c)"),
                ("(sub (sub $a $b) #c)", "(sub (sub $a #c) $b)"),
                ("(sub $a $b) #c)", "(sub $a $a) #c)"),
                ("rewrite", "combine"),
            ],
        ),
        (COMBINE, &[("\n $a", "\n $b"), ("$b) $b", "$b) $a")]),
    ];
    toymin().with(|model| {
        for (text, changes) in others {
            for (old, new) in changes {
                assert!(text.contains(old), "{old}");
                let changed = text.replace(old, new);
                assert_ne!(rule(model, text), rule(model, &changed), "{changed}");
            }
        }
    });
}

/// The result is in a fixed register. Then `$dst` is a value in between like any other.
#[test]
fn a_fixed_result_counts_and_dst_is_a_name() {
    const FIXED: &str = "select x\n (add $a $b) -> lr\n ADD rd=$a -> $dst rs=$b\n SETLR rs=$dst";
    toyshort().with(|model| {
        let renamed = FIXED.replace("$dst", "$t");
        assert_eq!(rule(model, FIXED), rule(model, &renamed));
        // No text has only another result, because the instructions write it too.
        let [fixed] = &RuleSet::parse(model, FIXED).unwrap().rules[..] else {
            panic!("one rule");
        };
        let mut other = fixed.clone();
        other.into = Some(model.abi.registers.stack_pointer);
        assert_ne!(fixed.into, other.into);
        assert_ne!(fixed.without_names(), other.without_names());
    });
}
