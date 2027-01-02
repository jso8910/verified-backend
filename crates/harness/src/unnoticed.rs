//! Whether the costs allow a submission that no visible program notices. Then no measurement
//! says whether it is right, and rules that only hidden programs need could disappear. **Nothing
//! here says that a rule is right.** The details are from Q547.
use std::{collections::BTreeSet, sync::Arc};

use rules::{Action, Rule, RuleSet, cases::KnownCases, compiler::Sides};

use crate::{
    log::Reason,
    proved::{Marked, set_of},
    review::selection,
    texts::{answer, fill},
    worthwhile::{Known, all_cases, compare_all, is_combine, is_rewrite, shown_costs},
};

/// The accepted rules before and after a submission.
pub struct Unnoticed<'m> {
    pub before: Vec<Marked<'m>>,
    pub after: Vec<Marked<'m>>,
    /// The names of the rules that go away, also if another one replaces them.
    pub removed: Vec<String>,
    pub new: Vec<Marked<'m>>,
}

/// A text for each rule for which the costs do not show that the change is right. A new `select`
/// rule can have a second one, which says that one comparison has no answer. None if they allow all
/// of it. An error says nothing about the rules.
pub fn cost_objections(
    cases: &Arc<KnownCases>,
    change: &Unnoticed,
) -> Result<Vec<String>, (Reason, String)> {
    let mut found = vec![];
    // The questions about costs, each with the rules that count for it.
    let (mut removed, mut added): (Vec<(RuleSet, Rule)>, Vec<_>) = (vec![], vec![]);
    for name in &change.removed {
        let mut old = change.before.iter();
        let old = old.find(|old| old.rule().name == *name);
        let old = old.expect("a removed rule was accepted");
        // Q535: nothing says what is left without it.
        if is_combine(old.rule()) || is_rewrite(old.rule()) {
            found.push(about(old.rule(), "unnoticed removal without costs", &[]));
            continue;
        }
        // Only with what is left afterwards, so that two removed rules never cover each other.
        removed.push(with(&change.after, old));
    }
    for new in &change.new {
        if is_rewrite(new.rule()) {
            found.push(about(new.rule(), "unnoticed rewrite", &[]));
            continue;
        }
        if is_combine(new.rule()) {
            let rules = set_of(&selection(&change.after));
            added.push((rules, new.rule().clone()));
            continue;
        }
        // With the rules that it replaces, so that one of the same cost is no gain (Q514), and
        // with the other new ones, so that one of two that do the same is enough (Q553).
        let others = change.new.iter();
        let others = others.filter(|other| other.rule().name != new.rule().name);
        let all: Vec<_> = change.before.iter().chain(others).cloned().collect();
        added.push(with(&all, new));
    }
    let ask = |asked: &[(RuleSet, Rule)], no_gain| {
        let asked = asked.iter().map(|(rules, rule)| (rules, rule));
        compare_all(cases, asked, |rule, comparisons| {
            objection(rule, no_gain, comparisons)
        })
    };
    found.extend(ask(&removed, None)?.into_iter().flatten());
    let answers = ask(&added, Some("unnoticed twice"))?;
    for ((_, rule), objections) in added.iter().zip(answers) {
        if objections.is_empty() {
            continue;
        }
        let own = change.new.iter().find(|new| new.rule().name == rule.name);
        // Perhaps the accepted rules alone are a reason. Then the agent hears that.
        let alone = match own.filter(|own| !is_combine(own.rule())) {
            Some(own) => {
                ask(&[with(&change.before, own)], Some("unnoticed without gain"))?.remove(0)
            }
            None => vec![],
        };
        found.extend(match alone.is_empty() {
            true => objections,
            false => alone,
        });
    }
    Ok(found)
}

/// These selection rules and this one, and the rule as it is there. If another one has a name
/// that is taken, it gets a new name. Nobody sees it.
fn with(others: &[Marked], rule: &Marked) -> (RuleSet, Rule) {
    let mut set = set_of(&selection(others));
    let mut taken = BTreeSet::from([rule.rule().name.clone()]);
    for other in &mut set.rules {
        while !taken.insert(other.name.clone()) {
            other.name.push('_');
        }
    }
    let rule = set_of(std::slice::from_ref(rule)).rules.remove(0);
    set.rules.push(rule.clone());
    (set, rule)
}

fn about(rule: &Rule, what: &str, more: &[(&str, &dyn std::fmt::Display)]) -> String {
    let name = format!("`{}`", rule.name);
    let rule: (&str, &dyn std::fmt::Display) = ("rule", &name);
    fill(what, &[&[rule], more].concat())
}

/// `no_gain` is the text for a new `select` rule that saves nothing. A removed rule has none.
fn objection(rule: &Rule, no_gain: Option<&str>, comparisons: Vec<Known>) -> Vec<String> {
    if no_gain.is_none() || is_combine(rule) {
        let objection = objection_to(rule, no_gain, &all_cases(comparisons));
        return objection.into_iter().collect();
    }
    // A new `select` rule only has to be better in one comparison (Q650).
    let each = comparisons.iter();
    let each: Option<Vec<_>> = each
        .map(|known| objection_to(rule, no_gain, known))
        .collect();
    // The first text is enough, but if another comparison has no answer, the agent hears that too.
    let has_answer =
        |known: &Known| matches!(known, Ok(sides) if !sides.iter().any(|side| side.is_estimate));
    let texts = each.unwrap_or_default().into_iter().zip(&comparisons);
    let shown = texts
        .enumerate()
        .filter(|(at, (_, known))| *at == 0 || !has_answer(known));
    let mut shown: Vec<_> = shown.map(|(_, (text, _))| text).collect();
    shown.dedup();
    shown
}

/// The same with the cases that count together.
fn objection_to(rule: &Rule, no_gain: Option<&str>, known: &Known) -> Option<String> {
    let is_new = no_gain.is_some();
    let sides = match known {
        Ok(sides) => sides,
        Err((_, why)) => return Some(about(rule, "unnoticed without an answer", &[("why", why)])),
    };
    // What a removed rule never did needs no other rule.
    if sides.is_empty() {
        return is_new.then(|| about(rule, "unnoticed never applies", &[]));
    }
    // An estimate can be too high, so it cannot show a gain. For a removed rule, it can only be
    // a reason too many (Q552).
    if is_new && sides.iter().any(|side| side.is_estimate) {
        let why = answer("estimated costs");
        return Some(about(rule, "unnoticed without an answer", &[("why", &why)]));
    }
    // The order in which the compiler chooses between rules.
    let is_gain = |side: &Sides| side.before.is_none_or(|before| side.after < Some(before));
    let (is_allowed, what) = match (&rule.action, no_gain) {
        // It waits otherwise, so this only fails if the rules have changed since.
        (Action::Combine(_), _) => (
            sides.iter().all(|side| side.is_cheaper() == Some(true)),
            "unnoticed combine without gain",
        ),
        // Q536: the compiler does not take it where another one is better.
        (_, Some(no_gain)) => (sides.iter().any(is_gain), no_gain),
        (_, None) => (!sides.iter().any(is_gain), "unnoticed removal"),
    };
    let costs = || match is_new {
        true => shown_costs(rule, sides.iter()),
        false => shown_costs(rule, sides.iter().filter(|side| is_gain(side))),
    };
    (!is_allowed).then(|| about(rule, what, &[("costs", &costs())]))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::{iter, time::Duration};

    use isa_abi::Abi;
    use isa_spec::machine::Machine;
    use model::TargetModel;
    use rules::{
        compiler::{Compiler, Free, Register, Stage, Tree},
        number::Number,
        operation::{Binary, Operation},
    };

    use super::*;
    use crate::{
        common::{LIMIT, model, model_within},
        worthwhile::{ESTIMATED, Undecided},
    };

    const ADD: &str = "select add\n(add $a $b)\nADD rd=$dst ra=$a rb=$b";
    const TURNED: &str = "select turned\n(add $a $b)\nADD rd=$dst ra=$b rb=$a";
    const SMALL: &str = "select small\n(value #c)\nif c >= 0 && c < 0x8000\n\
                         LUI rd=$zero imm=0\nADDI rd=$dst ra=$zero imm=c";
    const NARROW: &str = "select narrow\n(add $a #c)\nif c >= 0 && c < 16\n\
                          ADDI rd=$dst ra=$a imm=c";
    const WIDE: &str = "select wide\n(add $a #c)\nif c >= 0 && c < 0x8000\n\
                        ADDI rd=$dst ra=$a imm=c";

    fn asked(before: &[&str], removed: &[&str], new: &[&str]) -> Vec<String> {
        asked_on(model("toymin"), before, removed, new)
    }

    fn leaked(target: (Machine, Abi)) -> &'static TargetModel<'static> {
        let (machine, abi) = Box::leak(Box::new(target));
        Box::leak(Box::new(TargetModel::derive(machine, abi).unwrap()))
    }

    fn riscv() -> &'static TargetModel<'static> {
        leaked((isa_riscv::machine(), isa_riscv::abi::ilp32()))
    }

    pub(crate) fn or1k() -> &'static TargetModel<'static> {
        leaked((isa_or1k::machine(), isa_or1k::abi::abi()))
    }

    /// Q650: 2 cycles for each constant that fits.
    pub(crate) const EQUAL: &str = "select equal\n(select (ne $a #c) $b $c)\nSFEQI ra=$a imm=c\n\
                                    CMOV rd=$dst ra=$c rb=$b";
    /// What is left without [`EQUAL`]. The constant has a value in between, so it does not count
    /// where the result can be the stack pointer (Q649). Without it, the last resort is the opposite
    /// condition, for 2 cycles too. Beside it, the rule for two registers wins, for 4 cycles.
    ///
    /// **Tests with these rules depend on a last resort that never wins against a rule.** Q337 b
    /// changes that.
    pub(crate) const WITHOUT_EQUAL: [&str; 3] = [
        "select opposite\n(select (eq $a #c) $b $c)\nSFNEI ra=$a imm=c\nCMOV rd=$dst ra=$c rb=$b",
        "select general\n(select (ne $a $b) $c $d)\nSFEQ ra=$b rb=$a\nCMOV rd=$dst ra=$d rb=$c",
        "select constant\n(value #c)\nMOVHI rd=$t imm=zext(c + 32768 >> 16, 16)\n\
         XORI rd=$dst ra=$t imm=c",
    ];

    /// The rules are never proved here, so they may be wrong. Only what they cost counts.
    fn asked_on(
        model: &'static TargetModel<'static>,
        before: &[&str],
        removed: &[&str],
        new: &[&str],
    ) -> Vec<String> {
        let marked = |rules: &[&str]| -> Vec<_> {
            let rules = rules.iter();
            let marked = rules.map(|rule| Marked::new(model, rule, LIMIT));
            marked.map(|marked| marked.ok().unwrap()).collect()
        };
        let removed: Vec<_> = removed.iter().map(|&name| name.to_owned()).collect();
        let (before, new) = (marked(before), marked(new));
        let after = crate::proved::preview(before.clone(), &removed, new.clone()).unwrap();
        let change = Unnoticed {
            before,
            after,
            removed,
            new,
        };
        cost_objections(&KnownCases::new(model), &change).unwrap()
    }

    /// Exactly one objection, with this in it.
    fn refused(objections: &[String], expected: &str) {
        let [objection] = objections else {
            panic!("{objections:?}");
        };
        assert!(objection.contains(expected), "{objection}");
    }

    #[test]
    fn a_removed_rule_must_be_covered() {
        assert_eq!(asked(&[ADD, TURNED], &["turned"], &[]), [""; 0]);
        // Each of them alone is covered by the other one.
        let both = asked(&[ADD, TURNED], &["add", "turned"], &[]);
        assert_eq!(both.len(), 2, "{both:?}");
        assert!(both[0].starts_with("Without `add`"), "{both:?}");
        assert!(both[1].contains("no way to write it"), "{both:?}");
        // For some constants, or for more.
        let rules = [ADD, SMALL, NARROW, WIDE];
        assert_eq!(asked(&rules, &["narrow"], &[]), [""; 0]);
        refused(&asked(&rules, &["wide"], &[]), "This rule: 1 cycles");
    }

    /// Q527: a rule that changes the flags is no replacement for one that leaves them alone.
    #[test]
    fn a_rule_that_cannot_be_used_as_widely_covers_nothing() {
        let copy = "select copy\n(copy $a)\nMOV rd=$dst rs=$a";
        let flags = "select flags\n(copy $a)\nMOV rd=$dst rs=$a\nCMP rs=$dst rb=$dst";
        let objections = asked_on(model("toyshort"), &[copy, flags], &["copy"], &[]);
        refused(&objections, "Without `copy`");
        // Also where it would cost less.
        let slow = "select slow\n(copy $a)\nMOV rd=$t rs=$a\nMOV rd=$u rs=$t\nMOV rd=$dst rs=$u";
        let without_flags = flags.replace("\nCMP rs=$dst rb=$dst", "");
        for (other, is_enough) in [(flags, false), (&*without_flags, true)] {
            let objections = asked_on(model("toyshort"), &[slow, other], &["slow"], &[]);
            match is_enough {
                true => assert_eq!(objections, [""; 0]),
                false => refused(&objections, "Without `slow`"),
            }
        }
    }

    const COPIED: &str = "select copied\n(add $a $b)\nMOV rd=$t ra=$a\nADD rd=$dst ra=$t rb=$b";

    /// Q637: a value in between is never in the stack pointer, and that does not matter.
    #[test]
    fn a_copy_of_a_rule_with_a_value_in_between_covers_it() {
        let again = COPIED.replace("copied", "again");
        assert_eq!(asked(&[COPIED, &again], &["copied"], &[]), [""; 0]);
        refused(&asked(&[COPIED], &[], &[&again]), "for the same cost");
        // Only the objection about the new rule is left.
        let replaced = asked(&[COPIED], &["copied"], &[&again]);
        refused(&replaced, "`again` is new");
    }

    /// Q641: there can be no free register.
    #[test]
    fn a_rule_that_needs_one_more_register_covers_nothing() {
        let two = "select two\n(add $a $b)\nMOV rd=$t ra=$a\nMOV rd=$u ra=$b\n\
                   ADD rd=$dst ra=$t rb=$u";
        let long = "select long\n(add $a $b)\nMOV rd=$t ra=$a\nMOV rd=$u ra=$t\n\
                    MOV rd=$v ra=$u\nADD rd=$dst ra=$v rb=$b";
        refused(&asked(&[two, long], &["long"], &[]), "Without `long`");
        assert_eq!(asked(&[COPIED, long], &["long"], &[]), [""; 0]);
    }

    /// Q649: a value in between can share the register of the result, but is never in the stack
    /// pointer. So `far` needs a free register there, and `move_sp` does not.
    #[test]
    fn a_rule_that_needs_a_register_for_the_stack_pointer_covers_nothing() {
        let when = "if c >= -4096 && c < -2048 && (c & 15) == 0";
        let own = &*format!(
            "select move_sp\n(add sp #c) -> sp\n{when}\nADDI rd=sp rs1=sp imm=-2048\n\
             ADDI rd=sp rs1=sp imm=c + 2048"
        );
        let far = &*format!(
            "select far\n(add $a #c)\n{when}\nADDI rd=$t rs1=$a imm=-2048\n\
             ADDI rd=$dst rs1=$t imm=c + 2048"
        );
        let marked = [far, own].map(|rule| Marked::new(riscv(), rule, LIMIT).ok().unwrap());
        let set = set_of(&marked);
        let compiler = Compiler::new(riscv(), &set).unwrap();
        let sp = riscv().abi.registers.stack_pointer;
        for (name, has_way) in [("move_sp", true), ("far", false)] {
            let is_used: Vec<_> = compiler.rules().map(|rule| rule.name == name).collect();
            let operands = [
                Tree::Value(Register::Physical(sp)),
                Tree::Constant(Number::Literal(-4000)),
            ];
            let sum = Tree::operation(Operation::Binary(Binary::Add), operands);
            let free = Free::Only(vec![], Stage::BeforeExpansion);
            let found = compiler.select(&is_used, sum, 0, None, Some(sp), &free);
            assert_eq!(found.unwrap().failed.is_empty(), has_way, "{name}");
        }

        let removed = asked_on(riscv(), &[far, own], &["move_sp"], &[]);
        refused(&removed, "Without `move_sp`");
        // So it is also a gain as a new rule, although it is none beside all rules (Q650). But a second one is useless.
        assert_eq!(asked_on(riscv(), &[far], &[], &[own]), [""; 0]);
        let again = &*own.replace("move_sp", "again");
        let useless = asked_on(riscv(), &[far, own], &[], &[again]);
        refused(&useless, "for the same cost");
        let copied = asked_on(riscv(), &[far, own, again], &["move_sp"], &[]);
        assert_eq!(copied, [""; 0]);
    }

    /// Q650. This depends on a last resort that never wins, see [`WITHOUT_EQUAL`].
    #[test]
    fn a_rule_that_is_needed_beside_all_rules_stays() {
        let [opposite, general, constant] = WITHOUT_EQUAL;
        let rules = [EQUAL, opposite, general, constant];
        refused(
            &asked_on(or1k(), &rules, &["equal"], &[]),
            "Without `equal`",
        );
        // For the same reason, it is a gain as a new rule.
        assert_eq!(asked_on(or1k(), &WITHOUT_EQUAL, &[], &[EQUAL]), [""; 0]);
        // Without the rule for two registers, the last resort is left beside all rules too.
        let rules = [EQUAL, opposite, constant];
        assert_eq!(asked_on(or1k(), &rules, &["equal"], &[]), [""; 0]);
        let useless = asked_on(or1k(), &[opposite, constant], &[], &[EQUAL]);
        refused(&useless, "for the same cost");
    }

    /// The agent hears about the costs, and that one answer is missing.
    #[test]
    fn a_comparison_without_an_answer_is_named_too() {
        let set = RuleSet::parse(model("toymin"), &[ADD, TURNED].join("\n\n")).unwrap();
        let asked = |missing: Option<&str>| {
            let cases = KnownCases::new(model("toymin"));
            let rule = iter::once((&set, &set.rules[1]));
            let texts = compare_all(&cases, rule, |rule, mut known| {
                known.extend(missing.map(|why| Err((Undecided::Pattern, why.into()))));
                objection(rule, Some("unnoticed without gain"), known)
            });
            texts.unwrap().remove(0)
        };
        refused(&asked(None), "for the same cost");
        let both = asked(Some("it took too long"));
        assert_eq!(both.len(), 2, "{both:?}");
        assert!(both[0].contains("for the same cost"), "{both:?}");
        assert!(both[1].ends_with("it took too long"), "{both:?}");
    }

    /// An optimization of RV32IM wanted to replace these two by one for more masks each, and could
    /// not, because nothing counted as a replacement.
    #[test]
    fn rules_for_more_masks_replace_those_for_one() {
        // 0xfff needs a shift by 20, and each further bit one less.
        let bits: Vec<_> = (11..=30)
            .map(|bits| format!("(m>{})", (1_u32 << bits) - 1))
            .collect();
        let shift = format!("21 - ({})", bits.join("+"));
        let masks = "(and $a #m) 0)\nif (m & (m + 1)) == 0 && m > 2047";
        for (compare, last) in [
            ("eq", "SLTIU rd=$dst rs1=$t imm=1"),
            ("ne", "SLTU rd=$dst rs1=zero rs2=$t"),
        ] {
            let old = format!(
                "select old\n({compare} (and $a 65535) 0)\nSLLI rd=$t rs1=$a imm=16\n{last}"
            );
            let new =
                format!("select new\n({compare} {masks}\nSLLI rd=$t rs1=$a imm={shift}\n{last}");
            assert_eq!(asked_on(riscv(), &[&old], &["old"], &[&new]), [""; 0]);
        }
    }

    /// The same optimization wanted to leave only the constant that no other rule is for. Nothing
    /// is lost without the old rule, but the new one is no gain (Q514).
    #[test]
    fn a_narrower_copy_covers_the_old_rule_but_is_no_gain() {
        let old = "select branch_addi_bltu\n(branch (ltu $a #c) @l)\nADDI rd=$t1 rs1=$a imm=-c\n\
                   BLTU rs1=$a rs2=$t1 target=@l";
        let others = "select branch_sltiu_bne\n(branch (ltu $a #c) @l)\nSLTIU rd=$t1 rs1=$a imm=c\n\
                      BNE rs1=zero rs2=$t1 target=@l";
        let new = old.replace("@l)\n", "@l)\nif c == 2048\n");
        let removed = ["branch_addi_bltu"];
        // Only the old one is for 2048.
        let without = asked_on(riscv(), &[old, others], &removed, &[]);
        refused(&without, "Without `branch_addi_bltu`");
        let narrower = asked_on(riscv(), &[old, others], &removed, &[&new]);
        refused(
            &narrower,
            "`branch_addi_bltu` is new, and the accepted rules",
        );
    }

    #[test]
    fn a_new_rule_must_be_cheaper_for_some_constants() {
        let rules = [ADD, SMALL, NARROW];
        assert_eq!(asked(&rules, &[], &[WIDE]), [""; 0]);
        refused(&asked(&rules, &[], &[TURNED]), "`turned` is new");
        // One that saves something does not help the other one.
        refused(&asked(&rules, &[], &[WIDE, TURNED]), "`turned` is new");
        // Something that no rule could write.
        let or = "select or\n(or $a $b)\nOR rd=$dst ra=$a rb=$b";
        assert_eq!(asked(&rules, &[], &[or]), [""; 0]);
        let never = "select never\n(add $a #c)\nif c < 0 && c > 0\nADD rd=$dst ra=$a rb=$a";
        refused(&asked(&rules, &[], &[never]), "it never applies");
    }

    /// Q514, also if both have the same name.
    #[test]
    fn a_replacement_of_the_same_cost_is_no_gain() {
        for new in [TURNED, &TURNED.replace("turned", "add")] {
            refused(&asked(&[ADD], &["add"], &[new]), "for the same cost");
        }
        assert_eq!(asked(&[ADD, SMALL, NARROW], &["narrow"], &[WIDE]), [""; 0]);
    }

    /// Each comparison is about the rule that it names, and not about the other one with its name.
    #[test]
    fn a_replacement_with_the_same_name_has_its_own_cost() {
        let slow = "select add\n(add $a $b)\nMOV rd=$t ra=$a\nADD rd=$dst ra=$t rb=$b";
        let worse = asked(&[ADD], &["add"], &[slow]);
        let [removed, new] = &worse[..] else {
            panic!("{worse:?}");
        };
        assert!(removed.starts_with("Without `add`"), "{worse:?}");
        assert!(new.starts_with("`add` is new"), "{worse:?}");
        assert_eq!(asked(&[slow], &["add"], &[ADD]), [""; 0]);
    }

    /// Q553, also if one of them replaces an old rule with the same name.
    #[test]
    fn one_of_two_new_rules_is_enough() {
        let again = WIDE.replace("wide", "again");
        let enough = "One of them is enough";
        let replaced = NARROW.replace("ADDI", "XORI");
        for (removed, first) in [
            (&[][..], WIDE),
            (&["narrow"], &WIDE.replace("wide", "narrow")),
        ] {
            let both = asked(&[ADD, SMALL, &replaced], removed, &[first, &again]);
            assert_eq!(both.len(), 2, "{both:?}");
            assert!(both.iter().all(|why| why.contains(enough)), "{both:?}");
        }
        // The larger one does more than the other one.
        let rules = [ADD, SMALL];
        let both = asked(&rules, &[], &[WIDE, NARROW]);
        refused(&both, enough);
        assert!(both[0].starts_with("`narrow`"), "{both:?}");
        // The accepted rules are enough here.
        refused(
            &asked(&rules, &[], &[WIDE, TURNED]),
            "the accepted rules already",
        );
    }

    /// Q535, and nothing compares a new `rewrite` rule either.
    #[test]
    fn nothing_is_known_without_a_combine_or_rewrite_rule() {
        let combine = "combine cancel\n(add (sub $a $b) $b)\n$a";
        let sub = "select sub\n(sub $a $b)\nSUB rd=$dst ra=$a rb=$b";
        let rewrite = "rewrite twice\n(shl $a 1)\n(add $a $a)";
        let rules = [ADD, sub, combine, rewrite];
        for name in ["cancel", "twice"] {
            let expected = format!("`{name}` cannot be removed");
            refused(&asked(&rules, &[name], &[]), &expected);
        }
        refused(&asked(&[ADD], &[], &[rewrite]), "costs of `rewrite` rules");
        assert_eq!(asked(&[ADD, sub], &[], &[combine]), [""; 0]);
        let swapped = "combine swapped\n(add $a $b)\n(add $b $a)";
        refused(&asked(&[ADD], &[], &[swapped]), "Pattern: 1 cycles");
        // Some constants are not enough here.
        let some = "combine some\n(add (add $a #c) 1)\n(add $a #(c + 1))";
        let rules = [ADD, SMALL, NARROW];
        let not_all = "`some` is not cheaper for all of its constants";
        refused(&asked(&rules, &[], &[some]), not_all);
    }

    /// Q552: without the limit of the search, `new` costs as much as the others.
    #[test]
    fn an_estimate_is_no_gain() {
        let rules: Vec<_> = ESTIMATED.split("\n\n").collect();
        let new = "select new\n(mul $a 1)\nXOR rd=$dst ra=$a rb=$a";
        refused(&asked(&rules, &[], &[new]), "only an estimate");
        // These two take the search to its limit.
        let grows = |rule: &&str| {
            ["rewrite shift_both", "rewrite add_one"].contains(&rule.lines().next().unwrap())
        };
        let rules: Vec<_> = rules.into_iter().filter(|rule| !grows(rule)).collect();
        refused(&asked(&rules, &[], &[new]), "for the same cost");
    }

    #[test]
    fn no_answer_is_no_gain() {
        let slow = model_within("toymin", Duration::ZERO);
        let rule = |name, condition| {
            format!("select {name}\n(mul $a #c)\nif {condition}\nSUB rd=$dst ra=$a rb=$a")
        };
        let (old, new) = (rule("old", "c * 5 == 35"), rule("new", "c * 3 == 21"));
        let expected = "does not know whether the other rules";
        refused(&asked_on(slow, &[&old], &[], &[&new]), expected);
        refused(&asked_on(slow, &[&old, &new], &["new"], &[]), expected);
    }
}
