//! Areas: which lists are accepted, whose a rule is, and who decides about a submission.
#[allow(dead_code)] // This file needs only the models.
mod common;

use std::convert::Infallible;

use harness::areas::{Allowed, Area, Areas, Decision, Edit, Heard, Owner, Refused, Submission};
use model::TargetModel;
use rand::{RngExt, SeedableRng, rngs::StdRng};
use rules::{Rule, RuleSet, outline::Outline};

fn toy() -> &'static TargetModel<'static> {
    common::model("toymin")
}

fn area(name: &str, entries: &[&str]) -> Area {
    Area {
        name: name.into(),
        description: format!("the secret plan of {name}"),
        entries: entries.iter().map(|entry| entry.to_string()).collect(),
    }
}

/// "sums" and "shifts" have lists, and "large" has none.
fn areas(model: &TargetModel) -> Vec<Area> {
    let sums = area("sums", &["(add _ _)", "(ltu _ _)"]);
    let shifts = area("shifts", &["(shl _ _)", "(add _ (shl _ #_))"]);
    let all = vec![sums, shifts, area("large", &[])];
    Areas::new(model, true, all.clone()).unwrap();
    all
}

fn on(model: &TargetModel) -> Areas {
    Areas::new(model, true, areas(model)).unwrap()
}

fn rule(model: &TargetModel, name: &str, left_side: &str) -> Rule {
    // What it does is not important here, and nothing proves it.
    let text = format!("rewrite {name}\n  {left_side}\n  {left_side}\n");
    let mut rules = RuleSet::parse(model, &text).unwrap_or_else(|e| panic!("{left_side}: {e}"));
    rules.rules.remove(0)
}

fn by<'a>(agent: &'a str, area: &'a str, idea: &'a str, edits: &'a [Edit<'a>]) -> Submission<'a> {
    Submission {
        agent,
        area,
        idea,
        edits,
    }
}

/// Each new rule needs the ones that `needs` names, and nothing else.
fn complete(areas: &Areas, submission: &Submission, needs: &[(&str, &str)]) -> Vec<Decision> {
    let is_worthwhile = |rule: &Rule, with: &[&Rule]| {
        assert!(with.iter().any(|other| other.name == rule.name));
        let mut needed = needs.iter().filter(|(who, _)| *who == rule.name);
        Ok::<_, Infallible>(needed.all(|(_, what)| with.iter().any(|other| other.name == *what)))
    };
    let decisions = areas.check(submission);
    let decisions = areas.complete(submission, decisions, is_worthwhile);
    decisions.unwrap()
}

/// If no rule needs another one.
fn decide(areas: &Areas, submission: &Submission) -> Vec<Decision> {
    complete(areas, submission, &[])
}

const LIST: Decision = Decision::InScope(Allowed::List);
const ORCHESTRATOR: Decision = Decision::InScope(Allowed::Orchestrator);
const AUTHOR: Decision = Decision::InScope(Allowed::Author);
const NEEDED: Decision = Decision::InScope(Allowed::Needed);
const DENIED: Decision = Decision::Refused(Refused::Orchestrator);

fn others(area: &str) -> Decision {
    Decision::Refused(Refused::OtherArea(area.into()))
}

#[test]
fn wrong_lists() {
    let shl_both = ["(add (shl _ #_) _)", "(add (shl #_ _) _)"];
    let cases: Vec<(Vec<Area>, &str)> = vec![
        (
            vec![area("a", &["(add _ _)"]), area("b", &["(add _ _)"])],
            "are the same",
        ),
        (
            vec![area("a", &["(add _ #_)"]), area("b", &["(add #_ _)"])],
            "are the same",
        ),
        (
            vec![area("a", &["(ltu _ #_)"]), area("b", &["(gtu #_ _)"])],
            "are the same",
        ),
        (
            vec![area("a", &["(sub _ #_)"]), area("b", &["(sub #_ _)"])],
            "Add the entry `(sub #_ #_)`",
        ),
        // Two common parts, and only one of them is an entry.
        (
            vec![
                area("a", &[shl_both[0], "(add (shl #_ #_) _)"]),
                area("b", &[shl_both[1]]),
            ],
            "Add the entry `(add (shl _ #_) (shl #_ _))`",
        ),
        // The overlap is between the first and the last of three.
        (
            vec![
                area("a", &["(add (mul _ _) _)"]),
                area("b", &["(add _ _)"]),
                area("c", &["(add _ #_)"]),
            ],
            "Add the entry `(add (mul _ _) #_)`",
        ),
        (
            vec![area("a", &["(add _ (add _ (add _ _)))"])],
            "3 operations deep",
        ),
        (vec![area("a", &["(add $a _)"])], "`$a` is not allowed"),
        (vec![area("a", &[]), area("a", &[])], "two areas are named"),
    ];
    for (areas, expected) in cases {
        let error = Areas::new(toy(), true, areas).err().expect(expected);
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn overlaps_with_all_common_parts() {
    let entries = ["(add (shl _ #_) _)", "(add (shl #_ _) _)"];
    let parts = ["(add (shl #_ #_) _)", "(add (shl _ #_) (shl #_ _))"];
    // The common parts can be in either area, or in a third one.
    for owner in ["a", "b", "c"] {
        let mut all = vec![
            area("a", &entries[..1]),
            area("b", &entries[1..]),
            area("c", &[]),
        ];
        let owned = all.iter_mut().find(|area| area.name == owner).unwrap();
        owned.entries.extend(parts.map(String::from));
        let areas = Areas::new(toy(), true, all).unwrap();
        for left_side in ["(add $a (shl 1 2))", "(add (shl 3 $a) (shl $b 4))"] {
            let rule = rule(toy(), "both", left_side);
            assert_eq!(areas.area_of(&rule.pattern).unwrap().name, owner);
        }
    }
    // Inside one area, nothing has to be listed.
    Areas::new(toy(), true, vec![area("a", &entries)]).unwrap();
}

/// The property that counts: no left side belongs to two areas.
#[test]
fn at_most_one_area() {
    let model = toy();
    let mut parts = vec!["_".to_string(), "#_".into()];
    for operation in ["add", "shl"] {
        for operands in ["_ _", "_ #_", "#_ _"] {
            parts.push(format!("({operation} {operands})"));
        }
    }
    let mut entries = vec![];
    for a in &parts {
        entries.extend(parts.iter().map(|b| format!("(add {a} {b})")));
    }
    let outlines = entries
        .iter()
        .map(|text| Outline::parse(model, text).unwrap());
    let outlines: Vec<_> = outlines.collect();
    let left_sides = entries.iter().enumerate().map(|(index, text)| {
        let text = text.replace("#_", "7").replace('_', "$a");
        rule(model, &format!("r{index}"), &text).pattern
    });
    let left_sides: Vec<_> = left_sides.collect();

    let mut random = StdRng::seed_from_u64(1);
    let (mut accepted, mut with_overlap) = (0, 0);
    for _ in 0..3000 {
        let mut chosen: [Vec<usize>; 3] = Default::default();
        for _ in 0..random.random_range(2..7) {
            chosen[random.random_range(0..3)].push(random.random_range(0..entries.len()));
        }
        let lists = chosen.iter().zip(["a", "b", "c"]).map(|(chosen, name)| {
            let texts: Vec<_> = chosen
                .iter()
                .map(|index| entries[*index].as_str())
                .collect();
            area(name, &texts)
        });
        let Ok(areas) = Areas::new(model, true, lists.collect()) else {
            continue;
        };
        accepted += 1;
        for left_side in &left_sides {
            let all = chosen.iter().zip(["a", "b", "c"]);
            let all = all.flat_map(|(chosen, name)| chosen.iter().map(move |i| (name, *i)));
            let fitting: Vec<_> = all.filter(|(_, i)| outlines[*i].fits(left_side)).collect();
            let is_most_specific = |index: usize| {
                let this = &outlines[index];
                fitting.iter().all(|(_, other)| {
                    let other = &outlines[*other];
                    !this.fits(other.left_side()) || other.fits(this.left_side())
                })
            };
            let mut owners: Vec<_> = fitting
                .iter()
                .filter(|(_, i)| is_most_specific(*i))
                .collect();
            with_overlap += usize::from(fitting.len() > 1);
            owners.dedup_by_key(|(name, _)| *name);
            assert!(owners.len() <= 1, "{:?}", areas.state());
            let found = areas.area_of(left_side).map(|area| area.name.as_str());
            assert_eq!(found, owners.first().map(|(name, _)| *name));
        }
    }
    assert!(
        accepted > 100 && with_overlap > 1000,
        "{accepted} {with_overlap}"
    );
}

#[test]
fn who_decides_about_an_added_rule() {
    let model = toy();
    let areas = on(model);
    let cases = [
        ("(add $a $b)", "sums", LIST),
        ("(gtu $a $b)", "sums", LIST),
        // The more specific entry wins.
        ("(add $a (shl $b 2))", "sums", others("shifts")),
        ("(add (shl $b 2) $a)", "shifts", LIST),
        ("(add $a $b)", "shifts", others("sums")),
        ("(add $a $b)", "large", others("sums")),
        ("(sub $a $b)", "sums", Decision::Ask),
        ("(sub $a $b)", "large", Decision::Ask),
    ];
    for (text, area, expected) in cases {
        let rule = rule(model, "new", text);
        let decisions = decide(&areas, &by("agent", area, "idea", &[Edit::Add(&rule)]));
        assert_eq!(decisions, [expected], "{text} {area}");
    }
    // The kind of a rule makes no difference.
    let select = "select new\n  (add $a #c)\n  if c == 1\n  ADDI rd=$dst ra=$a imm=c\n";
    let select = RuleSet::parse(model, select).unwrap().rules.remove(0);
    for (area, expected) in [("sums", LIST), ("shifts", others("sums"))] {
        let decisions = decide(&areas, &by("agent", area, "idea", &[Edit::Add(&select)]));
        assert_eq!(decisions, [expected], "{area}");
    }
}

#[test]
fn replacing_and_removing() {
    let model = toy();
    let areas = on(model);
    let sum = rule(model, "sum", "(add $a $b)");
    let shift = rule(model, "shift", "(shl $a $b)");
    let other = rule(model, "other", "(sub $a $b)");
    let replace = |old, new| Edit::Replace { old, new };
    let cases = [
        (Edit::Remove(&sum), LIST),
        (Edit::Remove(&shift), others("shifts")),
        (Edit::Remove(&other), Decision::Ask),
        (replace(&sum, &sum), LIST),
        (replace(&shift, &sum), others("shifts")),
        (replace(&sum, &shift), others("shifts")),
        (replace(&other, &shift), others("shifts")),
        (replace(&other, &sum), Decision::Ask),
        (replace(&sum, &other), Decision::Ask),
    ];
    for (edit, expected) in cases {
        let found = decide(&areas, &by("agent", "sums", "idea", &[edit]));
        assert_eq!(found, std::slice::from_ref(&expected), "{edit:?}");
        // That a rule in scope needs it makes no difference, because it is not added.
        let user = rule(model, "user", "(add $a 1)");
        let edits = [Edit::Add(&user), edit];
        let needs = edit_name(edit).map(|name| ("user", name));
        let needs: Vec<_> = needs.into_iter().collect();
        let found = complete(&areas, &by("agent", "sums", "idea", &edits), &needs);
        assert_eq!(found, [LIST, expected], "{edit:?}");
    }
}

fn edit_name<'a>(edit: Edit<'a>) -> Option<&'a str> {
    match edit {
        Edit::Add(new) | Edit::Replace { new, .. } => Some(&new.name),
        Edit::Remove(_) => None,
    }
}

#[test]
fn one_decision_for_each_idea() {
    let model = toy();
    let mut areas = on(model);
    let first = rule(model, "first", "(sub $a $b)");
    let second = rule(model, "second", "(sub (add $a $b) $b)");
    let other = rule(model, "other", "(xor $a $b)");
    let compare = rule(model, "compare", "(lts $a $b)");
    let swapped = rule(model, "swapped", "(gts $a $b)");
    let sum = rule(model, "sum", "(add $a $b)");
    let one = |areas: &Areas, idea: &str, rule: &Rule| {
        decide(areas, &by("agent", "large", idea, &[Edit::Add(rule)])).remove(0)
    };

    assert!(areas.decide("good", &first, true));
    assert!(areas.decide("good", &compare, true));
    assert_eq!(one(&areas, "good", &first), ORCHESTRATOR);
    assert_eq!(one(&areas, "good", &second), ORCHESTRATOR);
    assert_eq!(one(&areas, "good", &swapped), ORCHESTRATOR);
    // Another operation or another idea is another question.
    assert_eq!(one(&areas, "good", &other), Decision::Ask);
    assert_eq!(one(&areas, "new", &first), Decision::Ask);

    assert!(areas.decide("bad", &first, false));
    assert_eq!(one(&areas, "bad", &second), DENIED);
    // The first answer stays.
    assert!(!areas.decide("bad", &second, true));
    assert_eq!(one(&areas, "bad", &first), DENIED);

    // The lists come first, also if the orchestrator allowed the idea.
    areas.decide("good", &sum, true);
    assert_eq!(one(&areas, "good", &sum), others("sums"));
    let mut lists = self::areas(model);
    lists[0].entries.push("(sub _ _)".into());
    areas.change(model, lists.clone()).unwrap();
    assert_eq!(one(&areas, "good", &first), others("sums"));
    // Wrong lists change nothing.
    lists[1].entries.push("(sub _ _)".into());
    areas.change(model, lists).unwrap_err();
    assert_eq!(one(&areas, "good", &first), others("sums"));
    areas.change(model, self::areas(model)).unwrap();
    assert_eq!(one(&areas, "good", &first), ORCHESTRATOR);

    areas.end_round();
    assert_eq!(one(&areas, "good", &first), Decision::Ask);
    assert_eq!(one(&areas, "bad", &first), Decision::Ask);
    assert_eq!((areas.counts().allowed, areas.counts().denied), (3, 1));
}

#[test]
fn until_the_end_of_the_round() {
    let model = toy();
    let mut areas = on(model);
    let old = rule(model, "old", "(sub $a $b)");
    let same = rule(model, "same", "(sub $a 1)");
    let different = rule(model, "different", "(xor $a $b)");
    let to_same = [Edit::Replace {
        old: &old,
        new: &same,
    }];
    let to_different = [Edit::Replace {
        old: &old,
        new: &different,
    }];
    let remove = [Edit::Remove(&old)];

    let add = [Edit::Add(&old)];
    let submission = by("author", "large", "idea", &add);
    let undecided = decide(&areas, &submission);
    assert!(areas.record(&submission, &undecided).is_err());
    areas.decide("idea", &old, true);
    let decisions = decide(&areas, &submission);
    areas.record(&submission, &decisions).unwrap();

    let ask = |areas: &Areas, agent: &str, edits: &[Edit]| {
        decide(areas, &by(agent, "large", "later", edits)).remove(0)
    };
    assert_eq!(ask(&areas, "author", &remove), AUTHOR);
    assert_eq!(ask(&areas, "author", &to_same), AUTHOR);
    // Another operation is a new question (Q342).
    assert_eq!(ask(&areas, "author", &to_different), Decision::Ask);
    // Another agent needs the orchestrator, also with the same area (Q341).
    assert_eq!(ask(&areas, "other", &remove), Decision::Ask);
    assert_eq!(ask(&areas, "other", &to_same), Decision::Ask);

    // After a crash, another agent continues.
    areas.take_over("author", "heir");
    assert_eq!(ask(&areas, "author", &remove), Decision::Ask);
    assert_eq!(ask(&areas, "heir", &remove), AUTHOR);
    // The new version belongs to its author too, and the old name to nobody.
    let submission = by("heir", "large", "later", &to_same);
    let decisions = decide(&areas, &submission);
    areas.record(&submission, &decisions).unwrap();
    assert_eq!(ask(&areas, "heir", &[Edit::Remove(&same)]), AUTHOR);
    assert_eq!(ask(&areas, "heir", &remove), Decision::Ask);

    let text = serde_json::to_string(areas.state()).unwrap();
    let state = serde_json::from_str(&text).unwrap();
    let continued = Areas::continued(model, state).unwrap();
    assert_eq!(continued.state(), areas.state());
    assert_eq!(ask(&continued, "heir", &[Edit::Remove(&same)]), AUTHOR);

    areas.end_round();
    assert_eq!(ask(&areas, "heir", &[Edit::Remove(&same)]), Decision::Ask);
}

fn sums<'a>(edits: &'a [Edit<'a>]) -> Submission<'a> {
    by("agent", "sums", "idea", edits)
}

/// They count as the same operation (Q342).
#[test]
fn an_author_swaps_a_comparison() {
    let model = toy();
    let mut areas = on(model);
    let less = rule(model, "less", "(lts $a $b)");
    let greater = rule(model, "greater", "(gts $a 1)");
    areas.decide("idea", &less, true);
    let add = [Edit::Add(&less)];
    let submission = by("author", "large", "idea", &add);
    let decisions = decide(&areas, &submission);
    areas.record(&submission, &decisions).unwrap();
    let edits = [Edit::Replace {
        old: &less,
        new: &greater,
    }];
    let found = decide(&areas, &by("author", "large", "later", &edits));
    assert_eq!(found, [AUTHOR]);
}

#[test]
fn rules_that_belong_together() {
    let model = toy();
    let mut areas = on(model);
    let user = rule(model, "user", "(add $a $b)");
    let shift = rule(model, "shift", "(shl $a $b)");
    let free = rule(model, "free", "(sub $a $b)");
    let idea = rule(model, "idea", "(xor $a $b)");
    let [user, shift, free, idea] = [&user, &shift, &free, &idea].map(Edit::Add);

    let edits = [user, shift, free];
    assert_eq!(
        areas.check(&sums(&edits)),
        [
            LIST,
            Decision::IfNeeded(Some(Refused::OtherArea("shifts".into()))),
            Decision::IfNeeded(None),
        ]
    );
    let found = complete(
        &areas,
        &sums(&edits),
        &[("user", "shift"), ("user", "free")],
    );
    assert_eq!(found, [LIST, NEEDED, NEEDED]);
    // Nobody needs one of them, or only one outside needs it, or it needs the one in scope.
    let found = complete(&areas, &sums(&edits), &[("user", "free")]);
    assert_eq!(found, [LIST, others("shifts"), NEEDED]);
    let found = complete(&areas, &sums(&edits), &[("user", "shift")]);
    assert_eq!(found, [LIST, NEEDED, Decision::Ask]);
    let found = complete(&areas, &sums(&[user, shift]), &[("shift", "user")]);
    assert_eq!(found, [LIST, others("shifts")]);
    // The rule in scope is not worthwhile even with everything.
    let needs = [("user", "shift"), ("user", "missing")];
    let found = complete(&areas, &sums(&[user, shift]), &needs);
    assert_eq!(found, [LIST, others("shifts")]);

    // A rule that waits for the orchestrator can bring another one, once it is allowed.
    let edits = [idea, shift, free];
    let needs = [("idea", "shift"), ("idea", "free")];
    let waits = Decision::IfNeeded(Some(Refused::OtherArea("shifts".into())));
    let found = complete(&areas, &sums(&edits), &needs);
    assert_eq!(found, [Decision::Ask, waits, Decision::IfNeeded(None)]);
    // If two need each other, one of them is a question.
    let found = complete(
        &areas,
        &sums(&[idea, free]),
        &[("idea", "free"), ("free", "idea")],
    );
    assert_eq!(found.iter().filter(|d| **d == Decision::Ask).count(), 1);
    let xor = rule(model, "idea", "(xor $a $b)");
    areas.decide("idea", &xor, true);
    let found = complete(&areas, &sums(&edits), &needs);
    assert_eq!(found, [ORCHESTRATOR, NEEDED, NEEDED]);

    // The one that fits no list belongs to its author. The other one to its area.
    areas.record(&sums(&edits), &found).unwrap();
    assert_eq!(areas.counts().needed, 2);
    let [shift, free] = [shift, free].map(|edit| match edit {
        Edit::Add(rule) => [Edit::Remove(rule)],
        _ => unreachable!(),
    });
    assert_eq!(decide(&areas, &sums(&shift)), [others("shifts")]);
    assert_eq!(decide(&areas, &sums(&free)), [AUTHOR]);
}

#[test]
fn appeals_and_refusals_are_counted() {
    let model = toy();
    let mut areas = on(model);
    assert!(areas.appeal("idea"));
    assert!(!areas.appeal("idea"));
    areas.end_round();
    assert!(!areas.appeal("idea"));
    assert!(areas.appeal("other"));
    assert_eq!(areas.counts().appeals, 2);

    let shift = rule(model, "shift", "(shl $a $b)");
    let edits = [Edit::Remove(&shift), Edit::Remove(&shift)];
    let submission = by("agent", "sums", "idea", &edits);
    let decisions = decide(&areas, &submission);
    areas.record(&submission, &decisions).unwrap();
    assert_eq!(areas.counts().refused, 1);
}

#[test]
fn without_areas() {
    let model = toy();
    let mut areas = Areas::new(model, false, self::areas(model)).unwrap();
    let texts = ["(add $a $b)", "(shl $a $b)", "(sub $a $b)"];
    let rules = texts.map(|text| rule(model, "any", text));
    for old in &rules {
        for new in &rules {
            let edits = [
                Edit::Add(new),
                Edit::Replace { old, new },
                Edit::Remove(old),
            ];
            let submission = by("agent", "sums", "idea", &edits);
            let decisions = decide(&areas, &submission);
            assert_eq!(decisions, vec![Decision::InScope(Allowed::AreasAreOff); 3]);
            areas.record(&submission, &decisions).unwrap();
            assert_eq!(areas.owner("sums", &old.pattern), Owner::Yours);
        }
    }
    assert!(areas.entries(model).is_empty());
    assert_eq!(areas.counts(), Default::default());
}

#[test]
fn what_agents_see() {
    let model = toy();
    let mut areas = on(model);
    let entries: Vec<_> = areas.entries(model).into_iter().collect();
    let expected = ["(add _ (shl _ #_))", "(add _ _)", "(ltu _ _)", "(shl _ _)"];
    assert_eq!(entries, expected);
    let owner = |areas: &Areas, text: &str| {
        let pattern = Outline::parse(model, text).unwrap();
        areas.owner("sums", pattern.left_side())
    };
    assert_eq!(owner(&areas, "(add _ #_)"), Owner::Yours);
    assert_eq!(owner(&areas, "(add (shl _ #_) _)"), Owner::Another);
    assert_eq!(owner(&areas, "(sub _ _)"), Owner::Nobody);

    let mut changed = self::areas(model);
    changed[2].entries.push("(sub _ _)".into());
    areas.change(model, changed).unwrap();
    assert!(areas.entries(model).contains("(sub _ _)"));
    assert_eq!(owner(&areas, "(sub _ _)"), Owner::Another);

    // The same words for each reason, so they contain no name.
    let heard = |decision: Decision| decision.heard().map(|heard| heard.to_string());
    for decision in [LIST, ORCHESTRATOR, AUTHOR, NEEDED] {
        assert_eq!(heard(decision).unwrap(), "in scope");
    }
    for decision in [others("shifts"), DENIED] {
        assert_eq!(decision.heard(), Some(Heard::Outside));
        assert_eq!(heard(decision).unwrap(), "outside of your area");
    }
    assert_eq!(heard(Decision::Ask), None);
    assert_eq!(heard(Decision::IfNeeded(None)), None);
}
