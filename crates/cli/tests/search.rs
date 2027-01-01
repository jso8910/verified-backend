//! The search must find by itself what each ISA can do with one instruction. Nothing
//! that it finds may be wrong, and what it does not know must stay visible.
use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

use cli::{targets, with_model};
use model::TargetModel;
use rules::{
    Action, Node, Rule, RuleSet,
    cost::least_cycles,
    work_list::{SearchState, WorkList},
};
use search::{
    Compared, Found, LIMIT, Progress, Undecided, Unread, Versions, candidates, find_and_measure,
    find_larger,
    judge::{Group, judge},
    pairs::{Search, pairs},
    pattern::{CONSTANTS, Kind, Pattern, REGISTERS, patterns},
    reading::read,
};

#[path = "../../../tests/hand_written.rs"]
mod hand_written;

fn hand_written(model: &TargetModel) -> RuleSet {
    let file = hand_written::rule_file(&model.machine.name);
    RuleSet::parse(model, &fs::read_to_string(file).unwrap()).unwrap()
}

/// The instructions for each pattern without a number or a symbol, in the order of the
/// catalogue.
fn general(model: &TargetModel, found: &Found) -> Vec<(String, String)> {
    let compared = found.compared.iter();
    let compared = compared.filter(|c| {
        ![" #", " @", " 0", " 1", " -1"]
            .iter()
            .any(|part| c.pattern.contains(part))
    });
    let all = compared.flat_map(|compared| {
        compared.proved.iter().map(|text| {
            let set = RuleSet::parse(model, text).unwrap();
            let form = set.rules[0].steps()[0].form;
            let name = &model.syntax.forms[form].form.name;
            (compared.pattern.clone(), name.clone())
        })
    });
    all.collect()
}

/// Compares what the search finds for any registers with what the manual says,
/// without branches.
fn finds(isa: &str, expected: &str) {
    with_model(isa, |model, _| {
        let (found, _) =
            find_and_measure(model, &patterns(), 1, LIMIT, &Progress::quiet()).unwrap();
        let undecided: Vec<&Undecided> = found.compared.iter().flat_map(|c| &c.undecided).collect();
        assert!(undecided.is_empty(), "{undecided:?}");
        let general = general(model, &found);
        let lines = general.iter().map(|(p, form)| format!("{p} {form}"));
        let expected: Vec<_> = expected.trim().lines().map(str::trim).collect();
        assert_eq!(lines.collect::<Vec<_>>(), expected);

        // The output is a rule file.
        let set = RuleSet::parse(model, &found.to_string()).unwrap();
        assert_eq!(set.rules.len(), found.rules().count());
        // So no rule of an agent has such a name by accident.
        let is_marked = |rule: &Rule| rule.name.starts_with("search.");
        assert!(set.rules.iter().all(is_marked));
        Ok(())
    })
    .unwrap();
}

/// OpenRISC can rotate.
#[test]
fn or1k() {
    finds(
        "or1k",
        "(copy $a) EXTWS
        (add $a $b) ADD
        (sub $a $b) SUB
        (mul $a $b) MUL
        (divu $a $b) DIVU
        (divs $a $b) DIV
        (and $a $b) AND
        (or $a $b) OR
        (xor $a $b) XOR
        (shl $a $b) SLL
        (shru $a $b) SRL
        (shrs $a $b) SRA
        (rotr $a $b) ROR
        (sext8 $a) EXTBS
        (sext16 $a) EXTHS
        (load8u $a) LBZ
        (load8s $a) LBS
        (load16u $a) LHZ
        (load16s $a) LHS
        (load32 $a) LWZ
        (store8 $a $b) SB
        (store16 $a $b) SH
        (store32 $a $b) SW",
    );
}

/// Lanai can count ones and zeros.
#[test]
fn lanai() {
    finds(
        "lanai",
        "(copy $a) ADD_R
        (add $a $b) ADD_R
        (sub $a $b) SUB_R
        (and $a $b) AND_R
        (or $a $b) OR_R
        (xor $a $b) XOR_R
        (ctlz $a) LEADZ
        (cttz $a) TRAILZ
        (ctlznz $a) LEADZ
        (cttznz $a) TRAILZ
        (ctpop $a) POPC
        (load8u $a) ULDB_SPLS_ZERO
        (load8s $a) LDB_SPLS_ZERO
        (load16u $a) ULDH_SPLS_ZERO
        (load16s $a) LDH_SPLS_ZERO
        (load32 $a) LD_RM_ZERO
        (store8 $a $b) STB_SPLS_ZERO
        (store16 $a $b) STH_SPLS_ZERO
        (store32 $a $b) ST_RM_ZERO",
    );
}

/// The instruction has only "less than", so its number is `c + 1`. If this wraps
/// around, an unsigned comparison is wrong, and a signed one has no such number.
#[test]
fn comparisons_with_or_equal() {
    for isa in ["rv32im", "toymin", "toymixed"] {
        with_model(isa, |model, _| {
            let patterns = patterns();
            let (mut candidates, _) = candidates(model, &patterns).unwrap();
            for (pattern, form, condition) in [
                ("(leu $a #c)", "SLTIU", Some("c != -1")),
                ("(les $a #c)", "SLTI", None),
            ] {
                let mut all = patterns.iter();
                let index = all.position(|p| p.node.text(model) == pattern);
                let group = std::mem::take(&mut candidates[index.unwrap()]);
                let judged = judge(model, &[Group::new(group)], LIMIT, 1)
                    .unwrap()
                    .remove(0);
                let texts: Vec<_> = judged.proved.iter().map(|rule| rule.text(model)).collect();
                let is_this = |text: &&String| {
                    let has_condition = text.contains("\n  if ");
                    text.contains(&format!("{form} "))
                        && text.contains("imm=c + 1")
                        && has_condition == condition.is_some()
                        && condition.is_none_or(|condition| text.contains(condition))
                };
                assert!(texts.iter().any(|text| is_this(&text)), "{isa}: {texts:?}");
            }
            Ok(())
        })
        .unwrap();
    }
}

/// The instructions of each rule that the search proves for some patterns.
fn proves(isa: &str, instructions: usize, expected: &[(&str, &[&str])]) {
    with_model(isa, |model, _| {
        let mut wanted = patterns();
        wanted.retain(|p| expected.iter().any(|(text, _)| *text == p.node.text(model)));
        assert_eq!(wanted.len(), expected.len(), "a pattern is unknown");
        proves_for(model, &wanted, instructions, expected);
        Ok(())
    })
    .unwrap();
}

fn proves_for(
    model: &TargetModel,
    patterns: &[Pattern],
    instructions: usize,
    expected: &[(&str, &[&str])],
) {
    let (found, _) =
        find_and_measure(model, patterns, instructions, LIMIT, &Progress::quiet()).unwrap();
    for (text, expected) in expected {
        let mut compared = found.compared.iter();
        let compared = compared.find(|c| c.pattern == *text).unwrap();
        assert!(compared.undecided.is_empty(), "{:?}", compared.undecided);
        let rules = compared.proved.iter().map(|rule| {
            // Without the name and the pattern.
            let lines = rule.lines().skip(2).map(str::trim);
            lines.collect::<Vec<_>>().join("; ")
        });
        let rules: Vec<_> = rules.collect();
        for rule in *expected {
            assert!(
                rules.iter().any(|known| known == rule),
                "{text}: {rules:#?}"
            );
        }
    }
}

/// OpenRISC's instructions for smaller unsigned numbers are `and` with one constant.
#[test]
fn instructions_for_one_constant() {
    proves(
        "or1k",
        1,
        &[
            (
                "(and $a #c)",
                &[
                    "if c == 255; EXTBZ rd=$dst ra=$a",
                    "if c == 65535; EXTHZ rd=$dst ra=$a",
                ],
            ),
            // It has no result for large distances, which must not count against a rule.
            ("(shl #c $a)", &["if c == 0; XOR rd=$dst ra=$a rb=$a"]),
        ],
    );
}

/// The result says where the search for constants stopped early.
#[test]
fn more_constants_than_the_search_looks_for() {
    with_model("or1k", |model, _| {
        let mut wanted = patterns();
        wanted.retain(|p| p.node.text(model) == "(eq $a #c)");
        let (found, _) = find_and_measure(model, &wanted, 1, LIMIT, &Progress::quiet()).unwrap();
        let expected = "SUB, XOR for more than 4 constants of (eq $a #c)";
        assert_eq!(found.left_out, [expected]);
        assert!(found.to_string().contains(expected));
        Ok(())
    })
    .unwrap();
}

/// Pairs on ISAs with different instructions: a value, flags, and parts of a constant.
#[test]
fn sequences_of_two() {
    proves(
        "or1k",
        2,
        &[
            (
                "(cttznz $a)",
                &["FF1 rd=$t1 ra=$a; ADDI rd=$dst ra=$t1 imm=-1"],
            ),
            (
                "(minu $a $b)",
                &["SFGTU ra=$a rb=$b; CMOV rd=$dst ra=$b rb=$a"],
            ),
        ],
    );
    proves(
        "rv32im",
        2,
        &[(
            "(value #c)",
            &["LUI rd=$t1 imm=zext(c + 2048 >> 12, 20); ADDI rd=$dst rs1=$t1 imm=sext(c, 12)"],
        )],
    );
    proves(
        "lanai",
        2,
        &[
            (
                "(eq $a $b)",
                &["SUBS_R rs1=$b rs2=$a rd=r0; SCC rd=$dst cond=\"eq\""],
            ),
            // The field has 16 bits, and a negative distance shifts to the right.
            (
                "(sext8 $a)",
                &["SH_RI rs1=$a imm=24 rd=$t1; SHA_RI rs1=$t1 imm=-24 rd=$dst"],
            ),
        ],
    );
    proves(
        "toyshort",
        2,
        &[(
            "(branch (eq $a $b) @l)",
            &["CMP rs=$b rb=$a; BEQ target=@l"],
        )],
    );
}

/// Fields with many bits get every number from -31 to 31. No pattern of the catalogue
/// needs one of the others on a toy ISA, so these patterns are only for this test.
#[test]
fn small_fixed_numbers() {
    with_model("toymin", |model, _| {
        let all = patterns();
        let copy = all.iter().find(|p| p.node.text(model) == "(copy $a)");
        let pattern = |number: i64| {
            let text = format!("select it\n (add $a {number})\n ADDI rd=$dst ra=$a imm=0");
            Pattern {
                node: parse(model, &text).remove(0).pattern,
                ..copy.unwrap().clone()
            }
        };
        proves_for(
            model,
            &[24, -24].map(pattern),
            1,
            &[
                ("(add $a 24)", &["ADDI rd=$dst ra=$a imm=24"]),
                ("(add $a -24)", &["ADDI rd=$dst ra=$a imm=-24"]),
            ],
        );
        Ok(())
    })
    .unwrap();
}

/// Every hand-written rule with one or two instructions and one operation, that is not
/// about certain registers, is among the candidates.
#[test]
fn finds_the_instructions_of_hand_written_rules() {
    let mut missed = vec![];
    let mut sequences = 0;
    for (machine, _) in targets() {
        with_model(&machine.name, |model, _| {
            let patterns = patterns();
            let (candidates, _) = candidates(model, &patterns).unwrap();
            let numbered = patterns.iter().enumerate();
            let indexes: BTreeMap<_, _> = numbered.map(|(i, p)| (p.node.text(model), i)).collect();
            // Only those that a hand-written rule with two instructions is for.
            let mut limits = vec![0; patterns.len()];
            for rule in hand_written(model).rules {
                if let ([_, _], Some(index)) = (
                    rule.steps(),
                    indexes.get(&renamed(&rule.pattern).text(model)),
                ) {
                    limits[*index] = u32::MAX;
                }
            }
            if machine.name == "arm7tdmi" {
                // Its other patterns, `copy` and `select`, each take more than a minute.
                let is_quick = |pattern: &Pattern| pattern.shape.kind == Kind::Branch;
                let all = limits.iter_mut().zip(&patterns);
                all.filter(|(_, pattern)| !is_quick(pattern))
                    .for_each(|(limit, _)| *limit = 0);
            }
            let start = Instant::now();
            let found = {
                let search = Search {
                    limits: &limits,
                    time: Duration::MAX,
                    most: usize::MAX,
                };
                pairs(model, &patterns, search, &Progress::quiet()).unwrap()
            };
            println!(
                "{}: {:?}, left out {:?}",
                machine.name,
                start.elapsed(),
                found.left_out
            );
            let pairs = found.candidates;
            let mut compared = 0;
            for rule in hand_written(model).rules {
                // A rule for tests, whose last instruction only overwrites flags.
                if rule.name == "symbol_with_flags" {
                    continue;
                }
                let forms: Vec<_> = rule.steps().iter().map(|step| step.form).collect();
                let least = forms.iter().map(|form| least_cycles(model, *form));
                let least: Vec<_> = least.collect();
                assert!(!least.contains(&0), "{}", rule.text(model));
                assert!(least.iter().sum::<u32>() <= rule.cost(model).unwrap());
                let all = match forms.len() {
                    1 => &candidates,
                    2 => &pairs,
                    _ => continue,
                };
                // The result goes to a certain register.
                if rule.into.is_some() {
                    continue;
                }
                let Some(index) = indexes.get(&renamed(&rule.pattern).text(model)) else {
                    continue;
                };
                if forms.len() == 2 && limits[*index] == 0 {
                    continue;
                }
                compared += 1;
                sequences += usize::from(forms.len() == 2);
                let has_same = |candidate: &Rule| {
                    let steps = candidate.steps().iter().map(|step| step.form);
                    steps.eq(forms.iter().copied())
                };
                if !all[*index].iter().any(has_same) {
                    missed.push(format!("{}: {}", machine.name, rule.name));
                }
            }
            assert!(compared >= 20, "{} {compared}", machine.name);
            Ok(())
        })
        .unwrap();
    }
    assert_eq!(missed, [""; 0]);
    assert!(sequences > 100, "{sequences}");
}

/// With the names that the search uses.
fn renamed(pattern: &Node) -> Node {
    fn rename(node: &Node, known: &mut Vec<String>, constants: &mut Vec<String>) -> Node {
        let find = |known: &mut Vec<String>, name: &String| {
            known.iter().position(|k| k == name).unwrap_or_else(|| {
                known.push(name.clone());
                known.len() - 1
            })
        };
        match node {
            Node::Operation(operation, operands) => {
                let operands = operands.iter().map(|o| rename(o, known, constants));
                Node::Operation(*operation, operands.collect())
            }
            Node::Register(name) => Node::Register(REGISTERS[find(known, name)].into()),
            Node::Constant(name) => Node::Constant(CONSTANTS[find(constants, name)].into()),
            other => other.clone(),
        }
    }
    rename(pattern, &mut vec![], &mut vec![])
}

/// `special_operations` in the machine tests shows that compiled C programs use
/// `l.ror`, `popc`, `leadz` and `trailz` with these hand-written rules. So they also
/// use them with the found ones, because these are the same.
#[test]
fn found_rules_are_those_that_programs_use() {
    for (isa, names) in [
        ("or1k", &["rotr"][..]),
        ("lanai", &["ctpop", "ctlz", "ctlznz", "cttz", "cttznz"]),
    ] {
        with_model(isa, |model, _| {
            let patterns = patterns();
            let (candidates, _) = candidates(model, &patterns).unwrap();
            for name in names {
                let rules = hand_written(model).rules.into_iter();
                let mut rules = rules.filter(|rule| rule.name == *name);
                let rule = rules.next().unwrap();
                let index = patterns
                    .iter()
                    .position(|p| p.node == rule.pattern)
                    .unwrap();
                let judged =
                    judge(model, &[Group::new(candidates[index].clone())], LIMIT, 1).unwrap();
                let [found] = &judged[0].proved[..] else {
                    panic!("{name}: {judged:?}");
                };
                let name = rule.name.clone();
                assert_eq!(
                    Rule {
                        name,
                        ..found.clone()
                    },
                    rule
                );
            }
            Ok(())
        })
        .unwrap();
    }
}

fn parse(model: &TargetModel, text: &str) -> Vec<Rule> {
    RuleSet::parse(model, text).unwrap().rules
}

/// Candidates can come from anywhere. Only the prover accepts one.
#[test]
fn only_proved_candidates_count() {
    with_model("toymin", |model, _| {
        // Wrong for one number in four billion, so random inputs do not find it.
        let nearly = "select nearly\n (eq $a 0x12345678)\n if 1 == 1\n SLTIU rd=$dst ra=$a imm=0\n";
        // No instructions at all.
        let rewrites = "rewrite wrong\n (sub $a $b)\n (add $a $b)\n\
            rewrite right\n (sub $a $b)\n (add (xor $b -1) (add $a 1))\n";
        let never = "select never\n (add $a #c)\n if c < 0 && c > 0\n ADDI rd=$dst ra=$a imm=c\n";
        let groups = [nearly, rewrites, never].map(|text| parse(model, text));
        let judged = judge(
            model,
            &groups
                .to_vec()
                .into_iter()
                .map(Group::new)
                .collect::<Vec<_>>(),
            LIMIT,
            2,
        )
        .unwrap();
        let counts = judged
            .iter()
            .map(|j| (j.proved.len(), j.undecided.len(), j.wrong.len()));
        assert_eq!(
            counts.collect::<Vec<_>>(),
            [(0, 0, 1), (1, 0, 1), (0, 0, 1)]
        );
        assert_eq!(judged[1].proved[0].name, "right");
        assert!(matches!(judged[1].proved[0].action, Action::Rewrite(_)));

        // Without any time, nothing is proved and nothing is wrong.
        let sum = parse(
            model,
            "select sum\n (add $a $b)\n ADD rd=$dst ra=$a rb=$b\n",
        );
        let judged = judge(model, &[Group::new(sum)], Duration::ZERO, 1).unwrap();
        assert!(judged[0].proved.is_empty() && judged[0].wrong.is_empty());
        assert_eq!(judged[0].undecided.len(), 1);
        Ok(())
    })
    .unwrap();
}

/// A better rule goes first, and others are kept only for other constants.
#[test]
fn keeps_what_is_needed() {
    with_model("toymin", |model, _| {
        let text = "select two\n (add $a #c)\n ADDI rd=$t ra=$a imm=c\n MOV rd=$dst ra=$t\n\
            select small\n (add $a #c)\n if c > 0\n ADDI rd=$dst ra=$a imm=c\n\
            select one\n (add $a #c)\n if c == 8\n ADDI rd=$dst ra=$a imm=8\n";
        let judged = judge(model, &[Group::new(parse(model, text))], LIMIT, 1).unwrap();
        let names: Vec<_> = judged[0].proved.iter().map(|rule| &*rule.name).collect();
        // `small` has no number of its own, and then `two` is still needed for 0 and
        // negative numbers.
        assert_eq!(names, ["small", "two"]);
        assert_eq!(judged[0].unneeded, 1);

        // Nobody tries 126. So a rule for all constants that are tried can hide that
        // another one is for more.
        let text = "select one\n (add $a #c)\n if c == 127\n ADDI rd=$dst ra=$a imm=c\n\
            select more\n (add $a #c)\n if c > 125 && c < 128\n ADDI rd=$dst ra=$a imm=c\n\
            select same\n (add $a #c)\n if c == 127\n ADDI rd=$dst ra=$a imm=127\n";
        let judged = judge(model, &[Group::new(parse(model, text))], LIMIT, 1).unwrap();
        let names: Vec<_> = judged[0].proved.iter().map(|rule| &*rule.name).collect();
        assert_eq!(names, ["one", "more"]);
        assert_eq!(judged[0].unneeded, 1);
        Ok(())
    })
    .unwrap();
}

/// A result with these rules, as if everything else had been compared.
fn result(model: &TargetModel, proved: &[&str], undecided: &[&str]) -> Found {
    let compared = patterns().into_iter().map(|pattern| {
        let is_same = |text: &&&str| parse(model, text)[0].pattern == pattern.node;
        search::Compared {
            pattern: pattern.node.text(model),
            proved: proved.iter().filter(is_same).map(|t| (*t).into()).collect(),
            undecided: undecided
                .iter()
                .filter(is_same)
                .map(|text| Undecided {
                    rule: (*text).into(),
                    reason: "time\nout".into(),
                })
                .collect(),
        }
    });
    Found::complete(model, Duration::from_secs(3), compared.collect())
}

/// The search makes no `combine` rules, so one in its result comes from a mistake or a changed
/// file. It would look like a sequence of no instructions.
#[test]
fn a_result_has_no_combine_rules() {
    with_model("toymin", |model, _| {
        let swapped = "combine swapped\n  (add $a $b)\n  (add $b $a)\n";
        for found in [
            result(model, &[swapped], &[]),
            result(model, &[], &[swapped]),
        ] {
            let mut list = WorkList::new(model, &hand_written(model)).unwrap();
            let error = found.add_to(model, &mut list).unwrap_err();
            assert_eq!(error, "`combine` rules are not allowed here: swapped");
        }
        Ok(())
    })
    .unwrap();
}

#[test]
fn the_work_list_tells_four_cases_apart() {
    with_model("toymin", |model, _| {
        let mut list = WorkList::new(model, &RuleSet { rules: vec![] }).unwrap();
        for entry in &list.entries {
            let state = entry.search.as_ref().map(|search| search.state);
            let is_frame = entry.name.starts_with("a copy") || entry.name.contains(" `r1");
            assert_eq!(state, (!is_frame && !entry.name.contains("far jump")).then_some(SearchState::NotSearched));
        }
        assert!(list.to_string().contains("Not searched for instructions"));

        let add = "select add\n  (add $a $b)\n  ADD rd=$dst ra=$a rb=$b\n";
        let shift = "select shift\n  (shl $a #c)\n  SLLI rd=$dst ra=$a shamt=c\n";
        let less = "select less\n  (branch (gts $a $b) @l)\n  BLT ra=$b rb=$a target=@l\n";
        let sub = "select sub\n  (sub $a $b)\n  SUB rd=$dst ra=$a rb=$b\n";
        let slow = "select slow\n  (add $a $b)\n  SUB rd=$dst ra=$b rb=$a\n";
        let mask = "select mask\n  (and $a #c)\n  ANDI rd=$dst ra=$a imm=c\n";
        let found = result(model, &[add, shift, less], &[sub, slow, mask]);
        found.add_to(model, &mut list).unwrap();
        let entry = |name: &str| {
            let mut entries = list.entries.iter();
            let entry = entries.find(|entry| entry.name == name).unwrap();
            let search = entry.search.clone().unwrap();
            let undecided = (search.undecided, search.undecided_with_numbers);
            (search.state, search.instructions, search.only_with_numbers, undecided)
        };
        let names = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
        let none = || (vec![], vec![]);
        // One that is not decided stays visible if another one is proved.
        let undecided = (names(&["SUB"]), vec![]);
        assert_eq!(entry("`add`"), (SearchState::Found, names(&["ADD"]), vec![], undecided.clone()));
        assert_eq!(entry("`sub`"), (SearchState::Undecided, vec![], vec![], undecided));
        assert_eq!(entry("`shl`"), (SearchState::NothingFits, vec![], names(&["SLLI"]), none()));
        assert_eq!(entry("`mul`"), (SearchState::NothingFits, vec![], vec![], none()));
        let with_number = (vec![], names(&["ANDI"]));
        assert_eq!(entry("`and`"), (SearchState::NothingFits, vec![], vec![], with_number));
        // A rule for the opposite or swapped comparison is enough.
        assert_eq!(entry("a branch on `lts`"), (SearchState::Found, names(&["BLT"]), vec![], none()));
        assert_eq!(entry("a branch on `ltu`").0, SearchState::NothingFits);

        let text = list.to_string();
        for part in [
            "One or two instructions can do these, but constants only if they fit into it: `add` (ADD), a branch on `lts` (BLT).",
            "Undecided: the prover did not decide whether these instructions can do these: `add` (SUB), `sub` (SUB), `and` (with a number: ANDI).",
            "A longer one, or one with other constants, can still exist: a constant, the address of a symbol, `copy`, `and`, `or`, `xor`, `shl` (with a number: SLLI)",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
        assert!(!text.contains("Not searched"));
        let json = serde_json::to_value(&list).unwrap();
        assert_eq!(json["entries"][3]["search"]["state"], "found");
        assert_eq!(json["entries"][4]["search"]["state"], "undecided");
        assert_eq!(json["entries"][4]["search"]["undecided"][0], "SUB");

        // An instruction that cannot run can do anything. So nothing says "no".
        let unknown = Found {
            cannot_run: vec!["DIV: a reason".into()],
            ..found.clone()
        };
        let mut list = WorkList::new(model, &hand_written(model)).unwrap();
        unknown.add_to(model, &mut list).unwrap();
        let states: Vec<_> = list.entries.iter().filter_map(|e| Some(e.search.as_ref()?.state)).collect();
        assert!(states.contains(&SearchState::Found));
        assert!(states.contains(&SearchState::Undecided));
        assert!(!states.contains(&SearchState::NothingFits));

        // The same if this is only about the candidates for one pattern.
        let partly = Found {
            not_compared: vec!["(mul $a $b)".into(), "(add $a $b)".into()],
            ..found.clone()
        };
        let mut list = WorkList::new(model, &RuleSet { rules: vec![] }).unwrap();
        partly.add_to(model, &mut list).unwrap();
        let state = |name: &str| {
            let entry = list.entries.iter().find(|e| e.name == name).unwrap();
            entry.search.as_ref().unwrap().state
        };
        assert_eq!(state("`mul`"), SearchState::Undecided);
        assert_eq!(state("`add`"), SearchState::Found);
        assert_eq!(state("`shl`"), SearchState::NothingFits);
        let line = "could not be compared with these: `mul`.";
        assert!(list.to_string().contains(line), "{list}");

        // "Nothing fits" needs a search that ended. Rules that were found stay found.
        let hasty = Found {
            not_searched: vec!["(mul $a $b)".into(), "(add $a $b)".into()],
            ..found.clone()
        };
        let mut list = WorkList::new(model, &hand_written(model)).unwrap();
        hasty.add_to(model, &mut list).unwrap();
        let state = |name: &str| {
            let entry = list.entries.iter().find(|e| e.name == name).unwrap();
            entry.search.as_ref().unwrap().state
        };
        assert_eq!(state("`mul`"), SearchState::NotSearched);
        assert_eq!(state("`add`"), SearchState::Found);
        assert_eq!(state("`shl`"), SearchState::NothingFits);
        let line = "; Not searched for sequences, because the time was over: (mul $a $b)\n";
        assert!(hasty.to_string().contains(line));

        // Printed as comments, because nothing has proved them.
        let printed = found.to_string();
        let rules: Vec<_> = parse(model, &printed);
        assert_eq!(rules.len(), 3);
        assert!(printed.contains("; Not decided: time out\n; select sub\n;   (sub $a $b)"));
        Ok(())
    })
    .unwrap();
}

/// Without any time for the solver, the result is not "nothing fits". Everything that
/// more time finds is named as undecided, also at entries that are covered.
#[test]
fn undecided_instructions_stay_visible() {
    with_model("toymin", |model, _| {
        let [found, hasty] = [LIMIT, Duration::ZERO].map(|limit| {
            find_and_measure(model, &patterns(), 1, limit, &Progress::quiet())
                .unwrap()
                .0
        });
        assert_eq!(hasty.rules().count(), 0);
        for (found, hasty) in found.compared.iter().zip(&hasty.compared) {
            assert_eq!(found.pattern, hasty.pattern);
            for rule in &found.proved {
                let is_named = |undecided: &Undecided| undecided.rule == *rule;
                // Names can have another number at the end.
                let body = |text: &str| text.split_once('\n').unwrap().1.to_owned();
                let mut undecided = hasty.undecided.iter();
                assert!(
                    undecided.any(|u| is_named(u) || body(&u.rule) == body(rule)),
                    "{rule}"
                );
            }
        }
        // The printed and the saved result name them.
        let printed = hasty.to_string();
        assert!(
            printed.contains(";   (add $a $b)\n;   ADD rd=$dst ra=$a rb=$b"),
            "{printed}"
        );
        let saved = Found::read(&hasty.save(), "toymin").unwrap();
        assert_eq!(saved, Some(hasty.clone()));

        let lists = [&found, &hasty].map(|found| {
            let mut list = WorkList::new(model, &hand_written(model)).unwrap();
            found.add_to(model, &mut list).unwrap();
            list
        });
        let mut named = 0;
        for (found, hasty) in lists[0].entries.iter().zip(&lists[1].entries) {
            assert_eq!(found.state, hasty.state);
            let (Some(found), Some(hasty)) = (&found.search, &hasty.search) else {
                continue;
            };
            assert_eq!(
                found.state == SearchState::NothingFits,
                hasty.state == SearchState::NothingFits
            );
            for name in &found.instructions {
                assert!(hasty.undecided.contains(name), "{name}");
                named += 1;
            }
            for name in &found.only_with_numbers {
                let undecided = [&hasty.undecided, &hasty.undecided_with_numbers];
                assert!(undecided.iter().any(|names| names.contains(name)), "{name}");
            }
        }
        assert!(named > 20, "{named}");
        assert!(
            lists[1]
                .to_string()
                .contains("whether these instructions can do these: a constant (")
        );
        Ok(())
    })
    .unwrap();
}

/// Which constant an instruction is for can be a question for the solver. Without an
/// answer, the instruction is named too, and not only for the constants that are tried.
#[test]
fn unanswered_questions_for_constants_stay_visible() {
    with_model("or1k", |model, _| {
        let mut wanted = patterns();
        wanted.retain(|p| p.node.text(model) == "(and $a #c)");
        let (found, _) =
            find_and_measure(model, &wanted, 1, Duration::ZERO, &Progress::quiet()).unwrap();
        for form in ["EXTBZ", "EXTHZ", "FF1"] {
            let text = format!("(and $a #c)\n  {form} rd=$dst ra=$a");
            let is_named = |undecided: &&Undecided| undecided.rule.contains(&text);
            let named = found.compared[0].undecided.iter().find(is_named);
            let reason = &named.expect(form).reason;
            assert!(
                reason.starts_with("for which constant, if any: "),
                "{reason}"
            );
        }
        Ok(())
    })
    .unwrap();
}

#[test]
fn saved_results() {
    with_model("toymin", |model, _| {
        let found = result(model, &[], &[]);
        assert_eq!(
            Found::read(&found.save(), "toymin"),
            Ok(Some(found.clone()))
        );
        // Only for the same ISA, specification, tool and Z3.
        assert_eq!(Found::read(&found.save(), "toyflags"), Ok(None));
        let changed = |change: fn(&mut Versions)| {
            let mut found = found.clone();
            change(&mut found.versions);
            Found::read(&found.save(), "toymin")
        };
        assert_eq!(changed(|v| v.tool.push('0')), Ok(None));
        assert_eq!(changed(|v| v.z3.push('0')), Ok(None));
        assert_eq!(changed(|v| v.specification = Some("0".into())), Ok(None));
        assert_eq!(changed(|v| v.specification = None), Ok(None));
        assert!(Found::read(&found.save()[1..], "toymin").is_err());
        // An older version did not have all fields. That is an error only if the file
        // claims to be of this version.
        let without = |tool: Option<&str>| {
            let mut saved: serde_json::Value = serde_json::from_str(&found.save()).unwrap();
            saved
                .as_object_mut()
                .unwrap()
                .remove("not_compared")
                .unwrap();
            if let Some(tool) = tool {
                saved["versions"]["tool"] = tool.into();
            }
            Found::read(&saved.to_string(), "toymin")
        };
        assert_eq!(without(Some("older")), Ok(None));
        assert!(without(None).unwrap_err().contains("not_compared"));

        // A folder instead of a revision can have changed, so it is never the same.
        let versions = Versions {
            specification: None,
            ..Versions::current()
        };
        assert!(!versions.allow(&versions) && Versions::current().allow(&Versions::current()));

        let versions = Versions::current();
        let lock = include_str!("../../../Cargo.lock");
        assert!(lock.contains(&format!("#{}\"", versions.specification.unwrap())));
        assert_eq!(versions.tool.len(), 64);
        // Such as "Z3 5.3.3.0", from the loaded library.
        assert!(versions.z3.contains(char::is_numeric), "{}", versions.z3);
        assert_eq!(versions.z3, prover::solver_version());
        Ok(())
    })
    .unwrap();
}

/// For each hand-written rule, whether the search has found the same instructions, and
/// otherwise the reason.
fn compare_with_hand_written(model: &TargetModel, found: &Found) -> Vec<(String, String)> {
    let forms = |rule: &Rule| -> Vec<_> { rule.steps().iter().map(|step| step.form).collect() };
    let all = hand_written(model).rules.into_iter().map(|rule| {
        let wanted = forms(&rule);
        let pattern = renamed(&rule.pattern).text(model);
        let into = |compared: &Compared| {
            let texts = compared
                .proved
                .iter()
                .chain(compared.undecided.iter().map(|u| &u.rule));
            let first = texts.flat_map(|text| parse(model, text)).next();
            first.and_then(|rule| rule.into)
        };
        let mut all = found.compared.iter().chain(&found.larger);
        let answer = match all.find(|c| c.pattern == pattern && into(c) == rule.into) {
            _ if wanted.is_empty() => "not compared: a rewrite".into(),
            None if rule.into.is_some() => {
                "no such pattern: its result has a certain register".into()
            }
            None => format!("no such pattern: {} instructions", wanted.len()),
            Some(compared) => {
                let texts = compared.proved.iter();
                let proved: Vec<_> = texts.flat_map(|text| parse(model, text)).collect();
                let undecided = compared.undecided.iter();
                let mut undecided = undecided.flat_map(|u| parse(model, &u.rule));
                let costs = |rules: &[Rule]| {
                    let costs = rules.iter().map(|rule| rule.cost(model).unwrap());
                    costs.max().unwrap_or(0)
                };
                if proved.iter().any(|rule| forms(rule) == wanted) {
                    "found".into()
                } else if undecided.any(|rule| forms(&rule) == wanted) {
                    "undecided".into()
                } else if !proved.is_empty() {
                    let cost = costs(std::slice::from_ref(&rule));
                    format!("others found, cost {} instead of {cost}", costs(&proved))
                } else if wanted.len() > 2 {
                    format!("not found: {} instructions", wanted.len())
                } else if found.not_searched.contains(&pattern) {
                    "not searched for sequences".into()
                } else {
                    "NOT FOUND".into()
                }
            }
        };
        (rule.name, answer)
    });
    all.collect()
}

/// Prints what each entry took. The designer chooses the limits from this. `VB_ISA`
/// names the ISA. `VB_SHAPE` is for some patterns only, such as `Value 2 1` for a value
/// from two registers and one constant.
#[test]
#[ignore = "a measurement"]
fn measure() {
    let isa = std::env::var("VB_ISA").expect("VB_ISA names an ISA");
    let instructions = std::env::var("VB_INSTRUCTIONS").map_or(2, |count| count.parse().unwrap());
    with_model(&isa, |model, _| {
        let mut patterns = patterns();
        if let Ok(wanted) = std::env::var("VB_SHAPE") {
            patterns.retain(|pattern| pattern.shape.to_string() == wanted);
            assert!(!patterns.is_empty(), "no pattern has this shape");
        }
        let write = |line: &str| eprintln!("{line}");
        let progress = Progress::new(&write);
        let (mut found, works) =
            find_and_measure(model, &patterns, instructions, LIMIT, &progress).unwrap();
        let start = Instant::now();
        (found.larger, found.unread) = find_larger(model, LIMIT).unwrap();
        let count = |all: &[Compared]| all.iter().map(|c| c.proved.len()).sum::<usize>();
        println!(
            "larger patterns: {:?}, {} rules, and {} rules of the catalogue",
            start.elapsed(),
            count(&found.larger),
            count(&found.compared)
        );
        let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        println!(
            "{}",
            status
                .lines()
                .find(|line| line.starts_with("VmHWM"))
                .unwrap_or("")
        );
        println!("looking: {:?}", works.looking);
        for (shape, effort) in &works.pairs.effort {
            println!("{shape:?} {effort:?}");
        }
        println!("questions for constants: {}", works.constants);
        for reason in &found.left_out {
            println!("left out: {reason}");
        }
        for (compared, work) in found.compared.iter().zip(&works.patterns) {
            let count = |steps: usize| {
                let rules = compared.proved.iter();
                let rules = rules.map(|text| RuleSet::parse(model, text).unwrap());
                rules
                    .filter(|set| set.rules[0].steps().len() == steps)
                    .count()
            };
            println!(
                "{:40} {} {} {:3} {:6} {:4} {:8.2}",
                compared.pattern,
                count(1),
                count(2),
                compared.undecided.len(),
                work.candidates,
                work.questions,
                work.time.as_secs_f64()
            );
        }
        println!("{found}");
        println!("Hand-written rules:");
        for (rule, answer) in compare_with_hand_written(model, &found) {
            println!("{answer:60} {rule}");
        }
        Ok(())
    })
    .unwrap();
}

/// One instruction can do several operations. Reading what it does finds these, with the
/// numbers and registers that it needs for them.
#[test]
fn reads_larger_patterns() {
    let memory = "(load16s (add $a #c))
        (load16u (add $a #c))
        (load32 (add $a #c))
        (load8s (add $a #c))
        (load8u (add $a #c))
        (shl $a (and $b 31))
        (shrs $a (and $b 31))
        (shru $a (and $b 31))
        (store16 (add $a #c) $b)
        (store32 (add $a #c) $b)
        (store8 (add $a #c) $b)";
    for (isa, more, unread) in [
        ("toyflags", "", ("J", "it always jumps")),
        // Its instruction keeps a register if a condition is false.
        (
            "toymixed",
            "(select (eq $a 0) $b 0)
            (select (eq $a 0) 0 $b)
            (select (ne $a 0) $b 0)
            (select (ne $a 0) 0 $b)
            (store16 (add $a #c) 0)
            (store32 (add $a #c) 0)
            (store8 (add $a #c) 0)",
            ("JR", "it jumps, but not to a label"),
        ),
        // Some instructions use the stack pointer without an operand for it.
        (
            "toyshort",
            "(add sp #c)
            (copy $a)
            (copy $a)
            (copy lr)
            (copy sp)
            (load32 (add sp #c))
            (store32 (add sp #c) $a)",
            ("BEQ", "it can read `flag_z`, which has no known value"),
        ),
    ] {
        with_model(isa, |model, _| {
            let (larger, all_unread) = find_larger(model, LIMIT).unwrap();
            assert!(larger.iter().all(|c| c.undecided.is_empty()));
            let mut found: Vec<_> = larger.iter().map(|c| &*c.pattern).collect();
            found.sort_unstable();
            let expected = memory.lines().chain(more.lines()).map(str::trim);
            let mut expected: Vec<_> = expected.filter(|line| !line.is_empty()).collect();
            expected.sort_unstable();
            assert_eq!(found, expected, "{isa}");
            let has_reason = |u: &Unread| (&*u.instruction, &*u.reason) == unread;
            assert!(all_unread.iter().any(has_reason), "{all_unread:?}");
            Ok(())
        })
        .unwrap();
    }
}

/// ARM shifts an operand before it uses it. All of its rules take minutes to prove, so
/// this is only about some.
#[test]
fn reads_shifted_operands() {
    with_model("arm7tdmi", |model, _| {
        let read = read(model, &patterns()).unwrap();
        for (pattern, instruction) in [
            ("(add $a (shl $b 5))", "ADD_RSI"),
            ("(sub (shrs $a 31) $b)", "RSB_RSI"),
            // The specification has a case for each kind of distance.
            ("(xor $a (shl $b $c))", "EOR_RSR"),
            ("(or $a (rotr $b $c))", "ORR_RSR"),
            ("(and $a (xor $b -1))", "BIC_R"),
            ("(add $a (mul $b $c))", "MLA"),
            ("(load8s (sub $a $b))", "LDRSB_R"),
            ("(store32 (add $a (shl $b 2)) $c)", "STR_R"),
        ] {
            let mut all = read.patterns.iter();
            let rules = all.find(|rules| rules[0].pattern.text(model) == pattern);
            let rules = rules.unwrap_or_else(|| panic!("{pattern} is not read"));
            let judged = judge(model, &[Group::new(rules.clone())], LIMIT, 1).unwrap();
            let form = judged[0].proved[0].steps()[0].form;
            assert_eq!(model.syntax.forms[form].form.name, instruction, "{pattern}");
        }
        Ok(())
    })
    .unwrap();
}

/// Rules that differ only in a number must not hide the others.
#[test]
fn similar_patterns_are_one_line() {
    with_model("toymin", |model, _| {
        let mut found = result(model, &[], &[]);
        let patterns = [
            "(add $a (shl $b 1))",
            "(add $a (shl $b 10))",
            "(add $a (shl $b 2))",
            "(and (shru $a 1) 1)",
            "(and (shru $a 2) 3)",
            "(or $a (xor $b -1))",
            "(xor $a (shl $b 1))",
            "(xor $a (shl $b 2))",
        ];
        let compared = patterns.map(|pattern| Compared {
            pattern: pattern.into(),
            proved: vec![String::new()],
            undecided: vec![],
        });
        found.larger = compared.into();
        let expected = [
            "(add $a (shl $b N)), N = 1, 2, 10",
            "(and (shru $a 1) 1)",
            "(and (shru $a 2) 3)",
            "(or $a (xor $b -1))",
            "(xor $a (shl $b N)), N from 1 to 2",
        ];
        assert_eq!(found.larger_patterns(), expected);
        Ok(())
    })
    .unwrap();
}

/// Random inputs are not enough for a sequence either.
#[test]
fn a_sequence_needs_a_proof() {
    with_model("toymin", |model, _| {
        // Wrong for one number in four billion, so random inputs do not find it.
        let text = "select nearly_pair\n (eq $a 0x12345678)\n if 1 == 1\n \
            SLTIU rd=$t1 ra=$a imm=0\n ADDI rd=$dst ra=$t1 imm=0\n";
        let judged = judge(model, &[Group::new(parse(model, text))], LIMIT, 1).unwrap();
        assert_eq!(
            (judged[0].proved.len(), &judged[0].wrong[..]),
            (0, &[0][..])
        );
        Ok(())
    })
    .unwrap();
}

/// Without time, larger patterns are named as undecided.
#[test]
fn undecided_larger_patterns_are_named() {
    with_model("toymin", |model, _| {
        let (larger, _) = find_larger(model, Duration::ZERO).unwrap();
        let is_named = |c: &Compared| c.proved.is_empty() && !c.undecided.is_empty();
        assert!(larger.iter().any(is_named));
        Ok(())
    })
    .unwrap();
}

/// The whole command, with a saved result with few rules, because the search takes long.
#[test]
fn a_run_with_only_the_search() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("search-only");
    let _ = fs::remove_dir_all(&folder);
    let run = folder.join("runs/first");
    fs::create_dir_all(&run).unwrap();
    with_model("toymin", |model, _| {
        let add = "select add\n  (add $a $b)\n  ADD rd=$dst ra=$a rb=$b";
        let wrong = "select sub\n  (sub $a $b)\n  ADD rd=$dst ra=$a rb=$b";
        // Only named, and never taken.
        let found = result(model, &[add], &[wrong]);
        assert_eq!(found.limit_seconds, 3);
        fs::write(run.join("search.json"), found.save()).unwrap();
        Ok(())
    })
    .unwrap();
    let vb = |arguments: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_vb"));
        let command = command.args(arguments).current_dir(&folder);
        let output = command
            .env("VB_RUNS", folder.join("runs"))
            .output()
            .unwrap();
        let text = |bytes| String::from_utf8(bytes).unwrap();
        match output.status.success() {
            true => Ok(text(output.stdout)),
            false => Err(text(output.stderr)),
        }
    };
    let search = |options: &[&str]| vb(&[&["run", "search", "toymin", "first"], options].concat());
    assert!(search(&["--second", "3"]).unwrap_err().contains("usage"));
    assert!(search(&["--seconds", "0"]).unwrap_err().contains("above 0"));
    assert!(
        search(&["--continue"])
            .unwrap_err()
            .contains("has not started")
    );
    let report = search(&["--seconds", "3"]).unwrap();
    for part in [
        "one operation: 1 found for 288 patterns. 1 candidates were not decided",
        "1 were taken and 0 left out",
    ] {
        assert!(report.contains(part), "{part}\n{report}");
    }
    assert!(report.contains("- time out\n    select sub"), "{report}");
    assert_eq!(fs::read_to_string(run.join("report.txt")).unwrap(), report);
    let rules = folder.join("rules/toymin/first/toymin.rules");
    assert_eq!(
        fs::read_to_string(&rules)
            .unwrap()
            .matches("select ")
            .count(),
        1
    );
    // Its proofs name the versions of now, so nothing is proved again.
    let proofs = rules.with_extension("proofs");
    let written = fs::read_to_string(&proofs).unwrap();
    let rules = rules.to_str().unwrap();
    let proved = vb(&["prove", "toymin", rules, "--seconds", "60"]).unwrap();
    assert!(proved.contains("1 proved, 0 wrong"), "{proved}");
    assert!(
        proved.contains("1 of the proofs were stored before"),
        "{proved}"
    );
    assert_eq!(fs::read_to_string(&proofs).unwrap(), written);

    // The run has ended, and asking again changes nothing.
    assert!(
        search(&["--seconds", "3"])
            .unwrap_err()
            .contains("already started")
    );
    assert_eq!(search(&["--continue", "--seconds", "3"]).unwrap(), report);
}
