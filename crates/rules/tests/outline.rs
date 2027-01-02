//! Patterns with `_`: which left sides fit them, and what two of them have in common.
mod common;

use common::{Target, toymin};
use model::TargetModel;
use rules::{Node, RuleSet, outline::Outline};

fn with_model(work: impl FnOnce(&TargetModel)) {
    toymin().with(work);
}

fn outline(model: &TargetModel, text: &str) -> Outline {
    Outline::parse(model, text).unwrap_or_else(|e| panic!("{text}: {e}"))
}

/// The left side of a rule. The second rule only makes it complete.
fn left_side(model: &TargetModel, text: &str) -> Node {
    // A branch has no value that a rewrite could give, so the action is the pattern.
    let rule = format!("rewrite test\n  {text}\n  {text}\n");
    let rules = RuleSet::parse(model, &rule).unwrap_or_else(|e| panic!("{text}: {e}"));
    rules.rules[0].pattern.clone()
}

#[test]
fn which_left_sides_fit() {
    let cases = [
        ("(add _ _)", "(add $a $b)", true),
        ("(add _ _)", "(add $a $a)", true),
        ("(add _ _)", "(add $a #c)", true),
        ("(add _ _)", "(add $a @s)", true),
        ("(add _ _)", "(add sp #c)", true),
        ("(add _ _)", "(add $a (mul $b (shl $c 2)))", true),
        ("(add _ _)", "(sub $a $b)", false),
        ("(add _ _)", "(shl (add $a $b) 2)", false),
        // A constant is one with a name or a number, and nothing else.
        ("(add _ #_)", "(add $a #c)", true),
        ("(add _ #_)", "(add $a 4)", true),
        ("(add _ #_)", "(add $a -4)", true),
        ("(add _ #_)", "(add $a $b)", false),
        ("(add _ #_)", "(add $a @s)", false),
        ("(add _ #_)", "(add $a sp)", false),
        ("(add _ #_)", "(add $a (shl $b #c))", false),
        // Swapped operands: the outer ones, the inner ones and both.
        ("(add _ #_)", "(add #c $a)", true),
        ("(add _ (mul _ #_))", "(add (mul $a #c) $b)", true),
        ("(add _ (mul _ #_))", "(add $b (mul #c $a))", true),
        ("(add _ (mul _ #_))", "(add (mul #c $a) $b)", true),
        ("(add _ (mul _ #_))", "(add (mul $a $c) $b)", false),
        ("(sub _ (mul _ #_))", "(sub $b (mul #c $a))", true),
        // The first order fits only one operand, and so does the second.
        ("(add (shl _ _) #_)", "(add (shl $a $b) $c)", false),
        // The order matters here.
        ("(sub _ #_)", "(sub $a #c)", true),
        ("(sub _ #_)", "(sub #c $a)", false),
        ("(shl _ #_)", "(shl #c $a)", false),
        // Comparisons.
        ("(ltu _ _)", "(gtu $b $a)", true),
        ("(gtu _ _)", "(ltu $b $a)", true),
        ("(ltu _ #_)", "(ltu $a #c)", true),
        ("(ltu _ #_)", "(gtu #c $a)", true),
        ("(ltu _ #_)", "(gtu $a #c)", false),
        ("(ltu _ #_)", "(ltu #c $a)", false),
        ("(ltu _ _)", "(lts $a $b)", false),
        ("(ltu _ _)", "(leu $a $b)", false),
        ("(ltu _ _)", "(geu $a $b)", false),
        ("(eq _ #_)", "(eq #c $a)", true),
        ("(eq _ _)", "(ne $a $b)", false),
        // Memory and branches.
        ("(store32 _ _)", "(store32 (add $a #c) $b)", true),
        ("(store32 (add _ #_) _)", "(store32 (add $a #c) $b)", true),
        ("(store32 (add _ #_) _)", "(store32 $a (add $b #c))", false),
        ("(store32 _ _)", "(store8 $a $b)", false),
        ("(branch _ _)", "(branch (ltu $a $b) @l)", true),
        ("(branch (ltu _ _) _)", "(branch (gtu $a $b) @l)", true),
        ("(branch (ltu _ _) _)", "(branch (eq $a $b) @l)", false),
        ("(branch _ #_)", "(branch (ltu $a $b) @l)", false),
        ("(value #_)", "(value #c)", true),
        ("(value #_)", "(value @s)", false),
    ];
    with_model(|model| {
        for (pattern, text, fits) in cases {
            let node = left_side(model, text);
            assert_eq!(
                outline(model, pattern).fits(&node),
                fits,
                "{pattern} {text}"
            );
        }
    });
}

#[test]
fn where_the_operations_are() {
    let all = |ways: &[&[usize]]| ways.iter().map(|way| way.to_vec()).collect();
    let cases: [(&str, &str, &[&[usize]]); _] = [
        ("(add _ _)", "(add (shl $a 2) $b)", &[&[]]),
        ("(add _ (shl _ #_))", "(add (shl $a 2) $b)", &[&[], &[0]]),
        ("(add _ (shl _ #_))", "(add $b (shl $a 2))", &[&[], &[1]]),
        // Either one can be the shift of the pattern.
        (
            "(add _ (shl _ #_))",
            "(add (shl $a 2) (shl $b 3))",
            &[&[], &[0], &[1]],
        ),
        (
            "(add _ (shl _ #_))",
            "(add (shl $a 2) (shl $b $c))",
            &[&[], &[0]],
        ),
        (
            "(ltu _ (add _ (mul _ _)))",
            "(gtu (add (mul $a $b) $c) (add $a $b))",
            &[&[], &[0], &[0, 0]],
        ),
        ("(add _ (shl _ #_))", "(add (shl $a $b) 2)", &[]),
    ];
    with_model(|model| {
        for (pattern, text, ways) in cases {
            let node = Node::parse(model, text).unwrap();
            let found = outline(model, pattern).places(&node);
            assert_eq!(found, all(ways), "{pattern} {text}");
        }
        for (text, error) in [
            ("(add $a", "a `(` has no `)`"),
            ("(add $a $b)\n(add $a $b)", "one line"),
            ("", "one line"),
        ] {
            let found = Node::parse(model, text).unwrap_err();
            assert!(found.contains(error), "{text}: {found}");
        }
    });
}

#[test]
fn refused_texts() {
    let cases = [
        ("(add $a _)", "`$a` is not allowed"),
        ("(add $_ _)", "`$_` is not allowed"),
        ("(add _ #c)", "`#c` is not allowed"),
        ("(add _ @s)", "`@s` is not allowed"),
        ("(add _ 3)", "`3` is not allowed"),
        ("(add _ -3)", "`3` is not allowed"),
        ("(add _ sp)", "`sp` is not allowed"),
        ("(add _ other)", "`other` is not allowed"),
        ("(plus _ _)", "unknown operation `plus`"),
        ("(_ _ _)", "unknown operation `_`"),
        ("(add _)", "`add` has 2 operands, not 1"),
        ("(add _ _ _)", "`add` has 2 operands, not 3"),
        ("(add _ _", "a `(` has no `)`"),
        ("(add _ _) (sub _ _)", "line 1"),
        ("(add _ _)\n(sub _ _)", "more than one pattern"),
        ("(add _ _) -> sp", "`sp` is not allowed"),
        ("", "no pattern"),
        ("; only a comment", "no pattern"),
        ("_", "must be an operation"),
        ("#_", "must be an operation"),
    ];
    with_model(|model| {
        for (text, expected) in cases {
            let error = Outline::parse(model, text).expect_err(text);
            assert!(error.contains(expected), "{text}: {error}");
            assert!(error.contains("`_` for anything"), "{text}: {error}");
        }
        for rule in [
            "rewrite test\n  (add _ $a)\n  $a\n",
            "rewrite test\n  (add $a $b)\n  (sub _ $a)\n",
        ] {
            let error = RuleSet::parse(model, rule).unwrap_err();
            assert!(error.contains("no register `_`"), "{error}");
        }
        // Here, `_` is only the name of a constant.
        let named = left_side(model, "(add $a #_)");
        assert!(outline(model, "(add _ #_)").fits(&named));
    });
}

#[test]
fn text_and_depth() {
    let cases = [
        ("(add _ _)", 1),
        ("(add _ (shl _ #_))", 2),
        ("(store32 (add _ (shl _ #_)) _)", 3),
        ("(select (ltu _ #_) _ _)", 2),
    ];
    with_model(|model| {
        for (text, depth) in cases {
            let read = outline(model, text);
            assert_eq!(read.text(model), text);
            assert_eq!(read.depth(), depth, "{text}");
        }
        let spaces = outline(model, "( add _\n   #_ ) ; a comment");
        assert_eq!(spaces.text(model), "(add _ #_)");
    });
}

#[test]
fn several_common_parts() {
    let cases: &[(&str, &str, &[&str])] = &[
        ("(add _ _)", "(sub _ _)", &[]),
        ("(add _ _)", "(add _ #_)", &["(add _ #_)"]),
        ("(sub #_ _)", "(sub _ #_)", &["(sub #_ #_)"]),
        ("(ltu _ #_)", "(gtu _ #_)", &["(ltu #_ #_)"]),
        ("(ltu _ #_)", "(gtu #_ _)", &["(ltu _ #_)"]),
        (
            "(add (shl _ #_) _)",
            "(add (shl #_ _) _)",
            &["(add (shl #_ #_) _)", "(add (shl _ #_) (shl #_ _))"],
        ),
        // The one with swapped operands is a part of the other.
        ("(add _ #_)", "(add _ #_)", &["(add _ #_)"]),
    ];
    with_model(|model| {
        for (a, b, expected) in cases {
            for (a, b) in [(a, b), (b, a)] {
                let found = outline(model, a).common(&outline(model, b));
                let texts: Vec<_> = found.iter().map(|part| part.text(model)).collect();
                assert_eq!(found.len(), expected.len(), "{a} {b}: {texts:?}");
                for part in expected.iter().map(|text| outline(model, text)) {
                    let is_same = |other: &Outline| {
                        other.fits(part.left_side()) && part.fits(other.left_side())
                    };
                    assert!(found.iter().any(is_same), "{a} {b}: {texts:?}");
                }
            }
        }
    });
}

/// Every operation of a few, with each of these operands.
fn all_of(operands: &[String]) -> Vec<String> {
    let mut texts = vec![];
    for operation in ["add", "sub", "ltu", "gtu"] {
        for a in operands {
            for b in operands {
                texts.push(format!("({operation} {a} {b})"));
            }
        }
    }
    texts
}

/// Outlines two operations deep, against left sides two operations deep.
#[test]
fn all_small_outlines() {
    let words = |words: [&str; 2]| words.map(String::from).to_vec();
    // Few operations inside: two that differ in whether their operands can be swapped.
    let inside = |leaves: Vec<String>| {
        let inner = all_of(&leaves).into_iter();
        let inner = inner.filter(|text| text.starts_with("(add") || text.starts_with("(sub"));
        [leaves.clone(), inner.collect()].concat()
    };
    let is_small = |text: &String| text.matches('(').count() <= 2 || text.starts_with("(add");
    with_model(|model| {
        let outlines = all_of(&inside(words(["_", "#_"]))).into_iter();
        let outlines: Vec<_> = outlines.filter(is_small).collect();
        let outlines: Vec<_> = outlines.iter().map(|text| outline(model, text)).collect();
        let left_sides = all_of(&inside(words(["$a", "7"])));
        let left_sides: Vec<_> = left_sides.iter().map(|t| left_side(model, t)).collect();
        assert!(outlines.len() > 150 && left_sides.len() > 350);
        let fitting: Vec<Vec<bool>> = outlines
            .iter()
            .map(|outline| left_sides.iter().map(|node| outline.fits(node)).collect())
            .collect();
        for (a, fits_a) in outlines.iter().zip(&fitting) {
            for (b, fits_b) in outlines.iter().zip(&fitting) {
                let what = || format!("{} {}", a.text(model), b.text(model));
                // The left sides have a value and a constant in every place, and each
                // operation. So they show every difference between the outlines.
                let is_part = fits_a.iter().zip(fits_b).all(|(a, b)| !a || *b);
                assert_eq!(b.fits(a.left_side()), is_part, "{}", what());
                let parts = a.common(b);
                for (node, (a, b)) in left_sides.iter().zip(fits_a.iter().zip(fits_b)) {
                    let fits_part = parts.iter().any(|part| part.fits(node));
                    assert_eq!(fits_part, *a && *b, "{} {}", what(), node.text(model));
                }
                for (i, part) in parts.iter().enumerate() {
                    let others = parts.iter().enumerate().filter(|(j, _)| i != *j);
                    let is_needed = others.into_iter().all(|(_, o)| !o.fits(part.left_side()));
                    assert!(is_needed, "{}: {}", what(), part.text(model));
                }
            }
        }
    });
}
