//! The search must find by itself what each ISA can do with one instruction. Nothing
//! that it finds may be wrong, and what it does not know must stay visible.
use std::{collections::BTreeMap, fs, path::Path, process::Command, time::Duration};

use cli::{targets, with_model};
use model::TargetModel;
use rules::{
    Action, Node, Rule, RuleSet,
    work_list::{SearchState, WorkList},
};
use search::{
    Found, LIMIT, Undecided, Versions, candidates, find,
    judge::judge,
    pattern::{CONSTANTS, REGISTERS, patterns},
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
        let found = find(model, LIMIT).unwrap();
        let undecided: Vec<&Undecided> = found.compared.iter().flat_map(|c| &c.undecided).collect();
        assert!(undecided.is_empty(), "{undecided:?}");
        let general = general(model, &found);
        let lines = general.iter().map(|(p, form)| format!("{p} {form}"));
        let expected: Vec<_> = expected.trim().lines().map(str::trim).collect();
        assert_eq!(lines.collect::<Vec<_>>(), expected);

        // The output is a rule file.
        let set = RuleSet::parse(model, &found.to_string()).unwrap();
        assert_eq!(set.rules.len(), found.rules().count());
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
                let judged = judge(model, vec![group], LIMIT, 1).unwrap().remove(0);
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

/// Every hand-written rule with one instruction and one operation, that is not about
/// certain registers, is among the candidates.
#[test]
fn finds_the_instructions_of_hand_written_rules() {
    let mut missed = vec![];
    for (machine, _) in targets() {
        with_model(&machine.name, |model, _| {
            let patterns = patterns();
            let (candidates, _) = candidates(model, &patterns).unwrap();
            let numbered = patterns.iter().enumerate();
            let indexes: BTreeMap<_, _> = numbered.map(|(i, p)| (p.node.text(model), i)).collect();
            let mut compared = 0;
            for rule in hand_written(model).rules {
                let [step] = rule.steps() else { continue };
                // The result goes to a certain register.
                if rule.into.is_some() {
                    continue;
                }
                let Some(index) = indexes.get(&renamed(&rule.pattern).text(model)) else {
                    continue;
                };
                compared += 1;
                let mut same = candidates[*index].iter();
                if !same.any(|candidate| candidate.steps()[0].form == step.form) {
                    missed.push(format!("{}: {}", machine.name, rule.name));
                }
            }
            assert!(compared >= 20, "{} {compared}", machine.name);
            Ok(())
        })
        .unwrap();
    }
    assert_eq!(missed, [""; 0]);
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
                let judged = judge(model, vec![candidates[index].clone()], LIMIT, 1).unwrap();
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
        let judged = judge(model, groups.to_vec(), LIMIT, 2).unwrap();
        let counts = judged
            .iter()
            .map(|j| (j.proved.len(), j.undecided.len(), j.wrong));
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
        let judged = judge(model, vec![sum], Duration::ZERO, 1).unwrap();
        assert!(judged[0].proved.is_empty() && judged[0].wrong == 0);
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
        let judged = judge(model, vec![parse(model, text)], LIMIT, 1).unwrap();
        let names: Vec<_> = judged[0].proved.iter().map(|rule| &*rule.name).collect();
        // `small` has no number of its own, and then `two` is still needed for 0 and
        // negative numbers.
        assert_eq!(names, ["small", "two"]);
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
    Found {
        isa: model.machine.name.clone(),
        versions: Versions::current(),
        limit_seconds: 3,
        compared: compared.collect(),
    }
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
        assert!(list.to_string().contains("Not searched for a single instruction"));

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
            "One instruction can do these, but constants only if they fit into it: `add` (ADD), a branch on `lts` (BLT).",
            "Undecided: the prover did not decide whether these instructions can do these: `add` (SUB), `sub` (SUB), `and` (with a number: ANDI).",
            "sequences were not tried: a constant, the address of a symbol, `copy`, `and`, `or`, `xor`, `shl` (with a number: SLLI)",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
        assert!(!text.contains("Not searched"));
        let json = serde_json::to_value(&list).unwrap();
        assert_eq!(json["entries"][3]["search"]["state"], "found");
        assert_eq!(json["entries"][4]["search"]["state"], "undecided");
        assert_eq!(json["entries"][4]["search"]["undecided"][0], "SUB");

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
        let [found, hasty] = [LIMIT, Duration::ZERO].map(|limit| find(model, limit).unwrap());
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
    assert!(
        report.contains("1 taken, 0 left out. 1 candidates were not decided"),
        "{report}"
    );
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
    // A copy, because the file with the proofs may not be in the folder of the run.
    fs::copy(&rules, folder.join("copy.rules")).unwrap();
    let proved = vb(&["prove", "toymin", "copy.rules", "--seconds", "60"]).unwrap();
    assert!(proved.contains("1 proved, 0 wrong"), "{proved}");

    // The run has ended, and asking again changes nothing.
    assert!(
        search(&["--seconds", "3"])
            .unwrap_err()
            .contains("already started")
    );
    assert_eq!(search(&["--continue", "--seconds", "3"]).unwrap(), report);
}
