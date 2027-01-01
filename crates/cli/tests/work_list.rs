//! The work list must name exactly what is missing, for every kind of entry.
use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    process::Command,
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};

use cli::{rule_files::proofs_of, targets, versions, with_model};
use model::{IdiomOperand, TargetModel};
use proofs::{Answer, Entry, Method, Origin, ProofFile, Way, rule_hash};
use rules::{
    Rule, RuleSet,
    stack_pointer::StackPointer,
    work_list::{Section, State, WorkList},
};

#[path = "../../../tests/hand_written.rs"]
mod hand_written;

fn text(isa: &str) -> String {
    fs::read_to_string(hand_written::rule_file(isa)).unwrap()
}

/// Answers for one ISA that several tests need. All of them use its own model.
#[derive(Default)]
struct Shared {
    /// Rules whose [`Rule::moves_sp`] is known. The prover needs only the rule and the model
    /// for it, so the other rules of a set make no difference.
    marked: Mutex<Vec<Rule>>,
    /// The list of each set of rules, so that nobody makes the same one twice.
    lists: Mutex<Vec<(RuleSet, Arc<OnceLock<WorkList>>)>>,
}

fn shared(isa: &str) -> Arc<Shared> {
    static ALL: Mutex<BTreeMap<String, Arc<Shared>>> = Mutex::new(BTreeMap::new());
    ALL.lock().unwrap().entry(isa.into()).or_default().clone()
}

/// Asks the prover about each rule only once, because it needs many seconds for some. One
/// thread at a time asks about the rules of an ISA, but about several of them at once.
fn marked(model: &TargetModel, text: &str) -> RuleSet {
    let mut rules = RuleSet::parse(model, text).unwrap();
    let shared = shared(&model.machine.name);
    let known = &mut *shared.marked.lock().unwrap();
    for rule in &mut rules.rules {
        let is_same = |old: &&Rule| {
            let moves_sp = rule.moves_sp;
            Rule {
                moves_sp,
                ..(*old).clone()
            } == *rule
        };
        rule.moves_sp = known.iter().find(is_same).and_then(|old| old.moves_sp);
    }
    rules.rules = programs::in_parallel(&rules.rules, |rule| {
        let rules = vec![rule.clone()];
        let mut alone = RuleSet { rules };
        prover::mark_all(model, &mut alone, Duration::from_secs(60)).unwrap();
        alone.rules.remove(0)
    });
    let new = rules.rules.iter().filter(|rule| !known.contains(rule));
    let new: Vec<_> = new.cloned().collect();
    known.extend(new);
    rules
}

fn list(model: &TargetModel, text: &str) -> WorkList {
    list_of(model, &marked(model, text))
}

/// The list of marked rules. Others can make other lists meanwhile.
fn list_of(model: &TargetModel, rules: &RuleSet) -> WorkList {
    let shared = shared(&model.machine.name);
    let list = {
        let mut lists = shared.lists.lock().unwrap();
        match lists.iter().find(|(known, _)| known == rules) {
            Some((_, list)) => list.clone(),
            None => {
                let list = Arc::default();
                lists.push((rules.clone(), Arc::clone(&list)));
                list
            }
        }
    };
    let list = list.get_or_init(|| WorkList::new(model, rules).unwrap());
    list.clone()
}

fn errors(list: &WorkList) -> Vec<&str> {
    list.errors().map(|entry| &*entry.name).collect()
}

/// The rule file without the rules that these lines start.
fn without(text: &str, names: &[&str]) -> String {
    let is_named = |rule: &&str| rule.lines().any(|line| names.contains(&line));
    let (named, others): (Vec<_>, Vec<_>) = text.split("\n\n").partition(is_named);
    assert_eq!(named.len(), names.len(), "{names:?}");
    others.join("\n\n")
}

/// Leaves out rules, adds others, and expects exactly these errors.
type Case<'a> = (&'a [&'a str], &'a str, &'a [&'a str]);

fn check(isa: &str, cases: &[Case]) {
    with_model(isa, |model, _| {
        let all = text(isa);
        let complete = list(model, &all);
        assert!(errors(&complete).is_empty(), "{complete}");
        // Three at the same time, because some lists need many seconds.
        let next = Mutex::new(cases.iter());
        let work = || {
            // Not in the condition of the loop, which would keep the lock.
            let take = || next.lock().unwrap().next();
            while let Some((names, added, expected)) = take() {
                let left = format!("{}\n\n{added}\n", without(&all, names));
                assert_eq!(errors(&list(model, &left)), *expected, "{isa} {names:?}");
            }
        };
        std::thread::scope(|scope| {
            for _ in 0..3 {
                scope.spawn(work);
            }
        });
        Ok(())
    })
    .unwrap();
}

#[test]
fn core_entries() {
    check(
        "toymin",
        &[
            // The rewrites `select_by_parts` and `select_shl_by_parts` need these too. Without
            // them, the compiler branches for the `select`.
            (&["select sub"], "", &["`sub`"]),
            (&["select and"], "", &["`and`"]),
            (&["select shl"], "", &["`shl`"]),
            (&["select or"], "", &["`or`"]),
            (&["select shru"], "", &["`shru`"]),
            (&["select shrs"], "", &["`shrs`"]),
            (
                &["select symbol"],
                "",
                &["the address of a symbol", "the address of a far jump"],
            ),
            (&["rewrite sext8"], "", &["`sext8`", "`load8s`"]),
            (&["rewrite sext16"], "", &["`sext16`", "`load16s`"]),
            // For `eq` and `ne`, whose rules need it, the compiler branches too.
            (&["select xor"], "", &["`xor`"]),
            // Only one of the rules for a kind of comparison is left out, or all.
            (&["select branch_eq"], "", &[]),
            (
                &["select branch_eq", "select branch_ne"],
                "",
                &["a branch on `eq`"],
            ),
            (
                &["select branch_ltu", "select branch_geu"],
                "",
                &["a branch on `ltu`"],
            ),
            (
                &["select branch_lts", "select branch_ges"],
                "",
                &["a branch on `lts`"],
            ),
            // All loads and stores, also those with an offset.
            (
                &["select load32", "select load32_offset"],
                "",
                &[
                    "`load32`",
                    "loading a register near `r14`",
                    "loading a register near `r13`",
                    "loading the return address near `r14`",
                    "`load32` at any distance from `r14`",
                    "`load32` at any distance from `r13`",
                ],
            ),
        ],
    );
}

/// A rule that is correct for values, but exposes the stack for a moment if its result
/// is the stack pointer, is no way to move it.
#[test]
fn a_rule_must_be_safe_for_the_stack_pointer() {
    let lower = |steps| format!("select lower\n (add $a #c)\n if c < 0\n {steps}");
    // The compiler copies `$a` to the result first, wherever `$a` is.
    let copied = "CMP_R rn=$a rm=$a\n SUB_I_COND rd=$a -> $dst rn=$a imm=-c cond=eq";
    let direct = "SUB_I rd=$dst rn=$a imm=-c";
    let missing: &[_] = &["adding -8 to `sp`"];
    let left_out: &[_] = &["select add_negative"];
    check(
        "arm7tdmi",
        &[
            (left_out, "", missing),
            (left_out, &lower(copied), missing),
            (left_out, &lower(direct), &[]),
        ],
    );
    with_model("arm7tdmi", |model, _| {
        let rules = format!(
            "{}\n\n{}",
            without(&text("arm7tdmi"), left_out),
            lower(copied)
        );
        let set = marked(model, &rules);
        assert_eq!(
            set.rules.last().unwrap().moves_sp,
            Some(StackPointer::MustNot)
        );
        // All at the same time, because each list needs many seconds.
        let answers = [
            StackPointer::Unknown,
            StackPointer::MustNot,
            StackPointer::May,
        ];
        let entries = programs::in_parallel(&answers, |answer| {
            let mut set = set.clone();
            set.rules.last_mut().unwrap().moves_sp = Some(*answer);
            let mut entries = list_of(model, &set).entries.into_iter();
            let entry = entries.find(|entry| entry.name == "adding -8 to `sp`");
            let entry = entry.unwrap();
            (entry.state, entry.problem.unwrap_or_default())
        });
        let [unknown, must_not, may] = &entries[..] else {
            panic!("one entry for each answer");
        };
        // Without an answer in time, the entry is just as open, but says why.
        let reason = "The rule `lower` matches, but the prover has no answer whether it may \
                      move the stack pointer";
        let (state, problem) = unknown;
        assert!(
            *state == State::Open && problem.contains(reason),
            "{problem}"
        );
        let (state, problem) = must_not;
        assert!(
            *state == State::Open && !problem.contains("lower"),
            "{problem}"
        );
        assert_eq!(may.0, State::Covered);
        Ok(())
    })
    .unwrap();
}

/// The frame pointer is reserved in functions that need one, so a jump that can name
/// nothing else cannot go through a borrowed register there. No rule can help.
#[test]
fn a_far_jump_needs_another_register_than_the_frame_pointer() {
    let (_, machine, abi) = cli::find_public("toyshort").unwrap();
    let mut model = TargetModel::derive(&machine, &abi).unwrap();
    let rules = marked(&model, &text("toyshort"));
    let jump = &model.idioms.jump_register;
    let mut operands = jump.operands.iter();
    let index = operands.position(|operand| *operand == IdiomOperand::Argument);
    let form = jump.form;
    let mut limit_to = |numbers: &[u8]| {
        let registers = &mut model.instructions[form].operands[index.unwrap()].registers;
        registers.retain(|(_, register)| numbers.contains(&register.identifier));
        assert_eq!(registers.len(), numbers.len());
        WorkList::new(&model, &rules)
    };
    let fp = abi.registers.frame_pointer.identifier;
    assert!(errors(&limit_to(&[fp - 1, fp]).unwrap()).is_empty());
    let error = limit_to(&[fp]).err().unwrap();
    assert!(error.contains("only name the frame pointer"), "{error}");
}

/// On Lanai, a call pushes 4 bytes, but the stack is aligned to 8. So the compiler needs
/// one step of 4, down in the prologue and up in the epilogue.
#[test]
fn a_step_after_a_call_that_pushes() {
    let limited = "select add_low\n (add $a #c)\n if (c & 7) == 0\n \
                   ADD_RI_LO rs1=$a imm=c rd=$dst";
    let missing: &[_] = &["adding 4 to `sp`"];
    let down = "select add_negative\n (add $a #c)\n if (c & 7) == 0\n \
                SUB_RI_LO rs1=$a imm=-c rd=$dst";
    let missing_down: &[_] = &["adding -4 to `sp`"];
    check(
        "lanai",
        &[
            (&["select add_low"], limited, missing),
            (&["select add_negative"], down, missing_down),
        ],
    );
}

#[test]
fn frame_entries() {
    // The rule for a sum needs a register for the number, but none is free.
    check(
        "toymin",
        &[
            (
                &["select add_constant"],
                "",
                &["adding -8 to `r14`", "adding 8 to `r14`"],
            ),
            (
                &["select load32_offset"],
                "",
                &[
                    "loading a register near `r14`",
                    "loading a register near `r13`",
                ],
            ),
            (
                &["select store32"],
                "",
                &[
                    "`store32` at any distance from `r14`",
                    "`store32` at any distance from `r13`",
                ],
            ),
            // Without a free register, the compiler goes on to the next rule.
            (
                &[],
                "select add_8\n (add $a 8)\n ADDI rd=$t ra=$a imm=4\n ADDI rd=$dst ra=$t imm=4",
                &[],
            ),
            // One with offsets from 0 to 8 is enough for no frame.
            (
                &["select store32_offset"],
                "select store32_offset\n (store32 (add $a #c) $v)\n if c >= 0 && c <= 8\n \
                 SW rs=$v imm=c ra=$a",
                &[
                    "storing a register near `r14`",
                    "storing a register near `r13`",
                ],
            ),
            // Nor is one that does not reach all saved registers.
            (
                &["select load32_offset"],
                "select load32_offset\n (load32 (add $a #c))\n if c >= 0 && c <= 20\n \
                 LW rd=$dst imm=c ra=$a",
                &["loading a register near `r14`"],
            ),
            // The address needs two registers, and a long jump has only one.
            (
                &["select symbol"],
                "select symbol\n (value @s)\n LUI rd=$high imm=reloc(\"%hi\", @s)\n \
                 MOV rd=$more ra=$high\n ORI rd=$dst ra=$more imm=reloc(\"%lo\", @s)",
                &["the address of a far jump"],
            ),
        ],
    );
    // The slots for a long jump are above those of the scavenger, and above a gap
    // that aligns the frame to 16 bytes.
    let up_to = |limit| {
        format!(
            "select load32_offset\n (load32 (add $a #c))\n if c >= 0 && c <= {limit}\n \
             LW rd=$dst offset=c rs1=$a"
        )
    };
    let near = [
        "loading a register near `sp`",
        "loading a register near `s0`",
    ];
    check(
        "rv32im",
        &[
            (&["select load32_offset"], &up_to(24), &near),
            (&["select load32_offset"], &up_to(28), &near[..1]),
        ],
    );
    check(
        "toyshort",
        &[
            (&["select copy"], "", &["a copy of a register"]),
            (&["select copy_from_sp"], "", &["a copy of `sp`"]),
            (&["select copy_to_sp"], "", &["a copy to `sp`"]),
            // These work only where LLVM can still choose a register.
            (
                &["select copy_to_sp"],
                "select copy_to_sp\n (copy $a) -> sp\n MOV rd=$t rs=$a\n SETSP rs=$t",
                &["a copy to `sp`"],
            ),
            (
                &["select copy_from_sp"],
                "select copy_from_sp\n (copy sp)\n MOVSP rd=$t\n MOV rd=$dst rs=$t",
                &["a copy of `sp`"],
            ),
            (
                &["select copy_from_lr"],
                "",
                &[
                    "a copy of a register",
                    "storing the return address near `sp`",
                ],
            ),
            (
                &["select load32_offset"],
                "",
                &["loading a register near `r7`"],
            ),
            (
                &["select load32_sp_offset"],
                "",
                &[
                    "loading a register near `sp`",
                    "loading the return address near `sp`",
                ],
            ),
        ],
    );
}

/// ARM's copies that change nothing else, also by adding 0.
const CLEAN_COPIES: [&str; 3] = ["select copy", "select add_constant", "select add_negative"];
/// Two of these rules without the copies.
const ONLY_ADDITIONS: &str = "\
    select add_constant\n (add $a #c)\n if c != 0\n ADD_I rd=$dst rn=$a imm=c\n\n\
    select add_negative\n (add $a #c)\n if c != 0\n SUB_I rd=$dst rn=$a imm=-c\n\n";

/// Constants of toyshort in rules that need more values at once than necessary.
const CONSTANTS: &[&str] = &["select constant_small", "select constant"];
const TWO_VALUES: &str = "select two\n (value #c)\n LDPC rd=$a target=pool(c - 1)\n \
     MOVI rd=$b imm=1\n ADD rd=$a -> $dst rs=$b";
const THREE_VALUES: &str = "select three\n (value #c)\n LDPC rd=$a target=pool(c - 3)\n \
     MOVI rd=$b imm=1\n MOVI rd=$d imm=2\n ADD rd=$a -> $e rs=$b\n ADD rd=$e -> $dst rs=$d";

/// Three values are in registers when the fourth instruction adds a number, which needs none.
const WITH_NUMBER: &str = "select number\n (value #c)\n LDPC rd=$a target=pool(c - 2)\n \
     MOVI rd=$b imm=1\n ADDI rd=$a -> $d imm=1\n ADD rd=$d -> $dst rs=$b";

/// The values of all rules for an access count together: the copy of the stack pointer
/// and the values of the constant. With real compilers, the first set of rules always
/// worked, and the second one failed in functions that need all registers.
#[test]
fn values_at_the_same_time() {
    let near_sp = [
        "`add` at any distance from `sp`",
        "`load8u` at any distance from `sp`",
        "`load8s` at any distance from `sp`",
        "`load16u` at any distance from `sp`",
        "`load16s` at any distance from `sp`",
        "`load32` at any distance from `sp`",
        "`store8` at any distance from `sp`",
        "`store16` at any distance from `sp`",
        "`store32` at any distance from `sp`",
    ];
    // Each rule needs one value, and only the whole chain needs four.
    let chain = "select even\n (value #c)\n if (c & 1) == 0\n LDPC rd=$dst target=pool(c)\n\n\
         rewrite odd\n (value #c)\n if (c & 1) == 1 && (c < 0 || c > 100)\n \
         (sub #(c + 3) (sub 4 1))";
    check(
        "toyshort",
        &[
            (CONSTANTS, TWO_VALUES, &[]),
            (CONSTANTS, WITH_NUMBER, &[]),
            (CONSTANTS, THREE_VALUES, &near_sp),
            (&["select constant"], chain, &near_sp),
        ],
    );
}

/// A store that still needs values after it has read the stored register for the last time
/// needs one more place. With real compilers, the first three rules stopped in functions that
/// need all registers.
#[test]
fn values_after_the_last_read_of_a_stored_register() {
    let stores = &["select store32", "select store32_offset"];
    let store = |instructions: &str| {
        format!(
            "select store\n (store32 $a $v)\n {instructions}\n\n\
             select store_lr\n (store32 $a lr)\n MOVLR rd=$t\n SW rs=$t imm=0 rb=$a\n\n\
             select store_fp\n (store32 (add r7 #c) $v)\n \
             if c >= 0 && c <= 20 && (c & 3) == 0\n SW rs=$v imm=c rb=r7"
        )
    };
    let across = store(
        "MOVI rd=$x imm=0\n MOVI rd=$z imm=0\n ADD rd=$x -> $y rs=$v\n \
         ADD rd=$y -> $w rs=$z\n SW rs=$w imm=0 rb=$a",
    );
    // The instruction that reads the register writes a new value.
    let written_there =
        store("MOVI rd=$z imm=0\n MOV rd=$y rs=$v\n ADD rd=$y -> $w rs=$z\n SW rs=$w imm=0 rb=$a");
    let made_later = store(
        "MOVI rd=$x imm=0\n ADD rd=$x -> $y rs=$v\n MOVI rd=$z imm=0\n \
         ADD rd=$y -> $w rs=$z\n SW rs=$w imm=0 rb=$a",
    );
    // Three before the last read, and two afterwards.
    let at_the_limit = store(
        "MOVI rd=$x imm=0\n MOVI rd=$z imm=0\n ADD rd=$x -> $q rs=$z\n \
         ADD rd=$q -> $y rs=$v\n ADDI rd=$y -> $w imm=1\n SW rs=$w imm=0 rb=$a",
    );
    let at_the_end = store(
        "MOVI rd=$x imm=0\n MOVI rd=$z imm=0\n ADD rd=$x -> $y rs=$z\n \
         ADD rd=$a -> $b rs=$y\n SW rs=$v imm=0 rb=$b",
    );
    let far = [
        "`store32` at any distance from `sp`",
        "`store32` at any distance from `r7`",
    ];
    check(
        "toyshort",
        &[
            (stores, &across, &far),
            (stores, &written_there, &far),
            (stores, &made_later, &far),
            (stores, &at_the_limit, &[]),
            (stores, &at_the_end, &[]),
        ],
    );
}

/// A result that must differ from an operand needs its register while the operand does. ARM's
/// `MUL` cannot write the register of its first factor, and `ADD_R` can. So only the rules with
/// `MUL` need a fourth value.
#[test]
fn values_beside_a_result_that_must_differ() {
    let others = [
        "select constant_small",
        "select constant_inverted",
        "select constant",
        "select add",
        "select add_inverted",
        "select add_late",
        "select add_too_high_first",
        "select add_sp_overwritten",
        "select add_sp_multiplied",
    ];
    let separate = |step: &str| {
        format!(
            "select add\n (add $a $b)\n ADD_R rd=$dst rn=$a rm=$b\n\n\
             select constant\n (value #c)\n LDR_I_PCREL rd=$t offset=pool(c)\n \
             MOV_I rd=$u imm=1\n MOV_I rd=$v imm=0\n {step}\n \
             ADD_R rd=$y rn=$x rm=$u\n ADD_R rd=$dst rn=$y rm=$v"
        )
    };
    // The flags make `add` one pseudo-instruction. It reads one new value and writes three.
    let together = |step: &str| {
        format!(
            "select constant\n (value #c)\n LDR_I_PCREL rd=$dst offset=pool(c)\n\n\
             select add\n (add $a $b)\n MOV_I rd=$t imm=1\n CMP_R rn=$t rm=$t\n \
             ADD_R_COND rd=$t -> $u rn=$t rm=$a cond=eq\n MOV_I rd=$v imm=0\n {step}"
        )
    };
    with_model("arm7tdmi", |model, _| {
        let left = without(&text("arm7tdmi"), &others);
        for (added, is_too_many) in [
            (separate("ADD_R rd=$x rn=$t rm=$u"), false),
            (separate("MUL rd=$x rm=$t rs=$u"), true),
            (together("ADD_R rd=$dst rn=$b rm=$v"), false),
            (together("MUL rd=$dst rm=$b rs=$v"), true),
        ] {
            let mut rules = RuleSet::parse(model, &format!("{left}\n\n{added}\n")).unwrap();
            for rule in &mut rules.rules {
                // Only the number of values matters here, and the prover would take longer.
                rule.moves_sp = Some(StackPointer::May);
            }
            let list = WorkList::new(model, &rules).unwrap();
            let mut entries = list.entries.iter();
            let entry = entries.find(|entry| entry.name == "`load8u` at any distance from `sp`");
            let problem = entry.unwrap().problem.as_deref();
            let needs_four = |problem: &str| problem.contains("4 new values at the same time");
            assert_eq!(
                problem.is_some_and(needs_four),
                is_too_many,
                "{added}: {problem:?}"
            );
            assert_eq!(errors(&list).is_empty(), !is_too_many, "{added}");
        }
        Ok(())
    })
    .unwrap();
}

/// After register allocation, the compiler cannot make a branch for a `select`.
#[test]
fn addresses_that_need_a_branch() {
    // The first rewrite is the only way to load a byte, until there is another one. That one
    // costs more. What they calculate does not matter here.
    let rules = without(
        &text("toyshort"),
        &["select load8u", "select load8u_offset"],
    ) + "\n\nrewrite load8u\n (load8u $a)\n \
           (and (load8s (select (eq $a 0) $a 5)) 255)\n";
    with_model("toyshort", |model, _| {
        let far = "`load8u` at any distance from `sp`";
        let without_other = list(model, &rules);
        let mut entries = without_other.errors();
        let entry = entries.find(|entry| entry.name == far);
        let problem = entry.unwrap().problem.as_ref().unwrap();
        let expected = "it needs a `select` without a rule, and the compiler cannot make a \
                        branch here any more";
        assert!(problem.starts_with(expected), "{problem}");

        let changes = "(xor ".repeat(20) + "(load8s $a)" + &*" 1)".repeat(20);
        let other = format!("\n\nrewrite without_branch\n (load8u $a)\n {changes}\n");
        let with_other = list(model, &(rules.clone() + &*other));
        assert!(!errors(&with_other).contains(&far));
        Ok(())
    })
    .unwrap();
}

/// Entries of the list are about one operation, but an access to the stack frame is made of
/// several. So here it needs one more rewrite inside each other than any entry, which is one
/// more than the limit. If counting gives up, the list must not say that the rules are
/// complete. Only the number of rewrites matters here, not what these calculate.
#[test]
fn values_that_cannot_be_counted() {
    let others = [
        "select constant",
        "select load8u",
        "select load8u_offset",
        "select add",
    ];
    let rules = without(&text("toyshort"), &others)
        + "\n\nselect pool\n (value #c)\n if (c & 1) == 0\n LDPC rd=$dst target=pool(c)\n\n\
           rewrite odd\n (value #c)\n if (c & 1) == 1 && (c < 0 || c > 100)\n \
           (sub #(c + 1) 1)\n\n\
           rewrite load8u\n (load8u $a)\n (rotl (load8s $a) 17)\n\n\
           rewrite rotl_more\n (rotl $a #c)\n if c > 0\n (rotl (xor $a 1) #(c - 1))\n\n\
           rewrite rotl_0\n (rotl $a 0)\n (xor $a 1)\n\n\
           rewrite add\n (add $a $b)\n (or $a $b)\n";
    with_model("toyshort", |model, _| {
        let list = list(model, &rules);
        let entry = list.errors().next().expect("one is open");
        let far = [
            "`load8u` at any distance from `sp`",
            "`load8u` at any distance from `r7`",
        ];
        assert_eq!(errors(&list), far);
        let problem = entry.problem.as_ref().unwrap();
        let start = "its new values cannot be counted: not decided";
        assert!(problem.starts_with(start), "{problem}");
        assert!(
            problem.ends_with("Fewer rewrites, or fewer rules for different constants, can help"),
            "{problem}"
        );
        assert!(marked(model, &rules).only_required(model).is_err());
        Ok(())
    })
    .unwrap();
}

/// The reason names all rules that need the values, and the number.
#[test]
fn reasons_for_too_many_values() {
    with_model("toyshort", |model, _| {
        let rules = format!(
            "{}\n\n{THREE_VALUES}\n",
            without(&text("toyshort"), CONSTANTS)
        );
        let list = list(model, &rules);
        let mut entries = list.entries.iter();
        let entry = entries.find(|entry| entry.name == "`store8` at any distance from `sp`");
        let problem = entry.unwrap().problem.as_ref().unwrap();
        let expected = "the rules `copy_from_sp`, `three` together need 4 new values at the same \
                        time, and the compiler has places for only 3, for example with `r0`, for \
                        #c = ";
        assert!(problem.starts_with(expected), "{problem}");
        Ok(())
    })
    .unwrap();
}

/// Once LLVM expands pseudo-instructions, fewer rules apply.
#[test]
fn entries_after_expansion() {
    let late = "select add_late";
    let with_flags = "select copy_with_flags";
    let clean = CLEAN_COPIES;
    let and = |others: &[&'static str]| [&clean, others].concat();
    let adds = ONLY_ADDITIONS;
    let symbol = "select symbol\n (value @s)\n LDR_I_PCREL rd=$dst offset=pool(@s)\n \
         CMP_I rn=$dst imm=0";
    let load = "select load32_offset\n (load32 (add $a #c))\n CMP_I rn=$a imm=0\n \
         LDR_I rd=$dst rn=$a offset=c";
    // This one needs `$t` again after it has changed it. Flags are in use then, so
    // it must be copied without changing them.
    let reads_again = "select add_late\n (add $a #c)\n if c < -65536\n \
         LDR_I_PCREL rd=$t offset=pool(c)\n CMP_R rn=$t rm=$t\n \
         ADD_R_COND rd=$t -> $sum rn=$t rm=$a cond=eq\n ADD_R rd=$dst rn=$sum rm=$t";
    let reads_again = format!("{reads_again}\n\n{adds}");
    // The same in the only rule for a sum of two registers.
    let only_sum = "select add\n (add $a $b)\n MOV_I rd=$t imm=0\n CMP_R rn=$t rm=$t\n \
         ADD_R_COND rd=$t -> $sum rn=$t rm=$a cond=eq\n ADD_R rd=$x rn=$sum rm=$t\n \
         ADD_R rd=$dst rn=$x rm=$b";
    let only_sum = format!("{only_sum}\n\n{adds}");
    let from_sp = ["select add_sp_overwritten", "select add_sp_multiplied"];
    check(
        "arm7tdmi",
        &[
            // No flag is in use yet when LLVM makes most copies.
            (&and(&[late]), adds, &[]),
            // But nothing would expand the instructions of this one.
            (&and(&[late, with_flags]), adds, &["a copy of a register"]),
            // `$t` and `$dst` of this one are one register, so nothing is copied.
            (&clean, adds, &[]),
            // The compiler can do without this rule, and calculates the number first.
            (&and(&[&[late], &from_sp[..]].concat()), &reads_again, &[]),
            (
                &and(&[&[late, "select add"], &from_sp[..]].concat()),
                &only_sum,
                &[
                    "`add` at any distance from `sp`",
                    "`add` at any distance from `r11`",
                ],
            ),
            (&["select symbol"], symbol, &["the address of a far jump"]),
            (
                &["select load32_offset"],
                load,
                &[
                    "loading a register near `sp`",
                    "loading a register near `r11`",
                ],
            ),
        ],
    );
    // No rule there has a value in flags between its instructions, except for
    // branches.
    check("toyshort", &[(&["select symbol"], "", &[])]);
}

#[test]
fn optional_entries() {
    check(
        "rv32im",
        &[
            // The compiler can do without this one.
            (&["select mul"], "", &[]),
            // Nor without these, although the rewrites for the other comparisons only lead
            // back to each other then. It branches, or calculates the opposite.
            (&["select ltu"], "", &[]),
            (&["select ne_zero"], "", &[]),
        ],
    );
    with_model("rv32im", |model, _| {
        let all = text("rv32im");
        let entry = |text: &str, name: &str| {
            let list = list(model, text);
            let entry = list.entries.iter().find(|entry| entry.name == name);
            entry.unwrap().clone()
        };
        assert_eq!(entry(&all, "`mul`").state, State::Covered);
        let mul = entry(&without(&all, &["select mul"]), "`mul`");
        assert_eq!((mul.state, mul.is_required), (State::Open, false));
        assert_eq!(mul.problem, None);
        // A rule for some operands does nothing until one covers all.
        let some = "rewrite rotl_8\n (rotl $a 8)\n (or (shl $a 8) (shru $a 24))\n";
        let general = "rewrite rotl\n (rotl $a $b)\n \
            (or (shl $a (and $b 31)) (shru $a (and (sub 0 $b) 31)))\n";
        let with = |rules: &[&str]| format!("{all}\n{}", rules.join("\n"));
        let rotl = entry(&with(&[some]), "`rotl`");
        assert_eq!((rotl.state, rotl.is_required), (State::Open, false));
        let problem = rotl.problem.unwrap();
        assert!(problem.contains("without effect") && problem.contains("`rotl_8`"));
        assert_eq!(
            entry(&with(&[some, general]), "`rotl`").state,
            State::Covered
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn warnings_about_unused_rules() {
    with_model("toymin", |model, _| {
        let all = text("toymin");
        let warning = |rule: &str, name: &str| {
            let list = list(model, &format!("{all}\n{rule}\n"));
            let mut own = list.warnings.into_iter().filter(|w| w.rule == name);
            own.next().map(|warning| warning.text)
        };
        let sub =
            |condition: &str| format!("rewrite sub_c\n (sub $a #c){condition}\n (add $a #(-c))\n");
        assert_eq!(warning(&sub(""), "sub_c"), None);
        // Another rule covers all constants, or only some.
        let two = format!(
            "{}\n{}",
            sub("\n if c > 5"),
            sub("").replace("sub_c", "other")
        );
        let covered = warning(&two, "sub_c").unwrap_or_default();
        assert_eq!(covered, "", "the first one in the file comes first");
        assert_eq!(warning(&two, "other"), None);
        let two = format!(
            "{}\n{}",
            sub("").replace("sub_c", "other"),
            sub("\n if c > 5")
        );
        assert!(
            warning(&two, "sub_c")
                .unwrap()
                .contains("always a better way")
        );
        let never = warning(&sub("\n if c > 5 && c < 5"), "sub_c").unwrap();
        assert!(never.contains("no constants"), "{never}");
        // The compiler also tries operands in the other order.
        let order = |name: &str, pattern: &str| {
            format!("rewrite {name}\n {pattern}\n (sub (add $a $c) $b)\n")
        };
        let two = [
            order("one", "(add (sub $a $b) $c)"),
            order("other", "(add $c (sub $a $b))"),
        ];
        assert_eq!(warning(&two.join("\n"), "one"), None);
        let covered = warning(&two.join("\n"), "other").unwrap_or_default();
        assert!(covered.contains("always a better way"), "{covered}");
        // Neither LLVM nor a replacement makes these.
        let clmul = "rewrite clmul\n (clmul $a $b)\n (xor $a $b)\n";
        assert!(warning(clmul, "clmul").unwrap().contains("never makes"));
        let user = "rewrite user\n (fshl $a $a 3)\n (clmul $a $a)\n";
        assert_eq!(warning(&format!("{clmul}\n{user}"), "clmul"), None);
        let inside = "rewrite inside\n (add (load32 $a) $b)\n (add $b $a)\n";
        assert!(warning(inside, "inside").unwrap().contains("`load32`"));
        let inside = "rewrite inside\n (add (rotl $a 3) $b)\n (add $b $a)\n";
        assert!(warning(inside, "inside").unwrap().contains("`rotl`"));
        Ok(())
    })
    .unwrap();
    // LLVM turns a branch around with the rule for the opposite comparison. The
    // rule for `ltu` comes before the one for `gtu` otherwise.
    with_model("or1k", |model, _| {
        let all = text("or1k");
        let is_unused = |text: &str, rule: &str| {
            let list = list(model, text);
            list.warnings.iter().any(|warning| warning.rule == rule)
        };
        assert!(!is_unused(&all, "branch_gtu"));
        assert!(!is_unused(&all, "branch_geu"));
        assert!(is_unused(
            &without(&all, &["select branch_leu"]),
            "branch_gtu"
        ));
        // Not for constants that the opposite rule does not have.
        let equal = |name: &str, comparison: &str, condition: &str, form: &str| {
            format!(
                "select {name}\n (branch ({comparison} $a #c) @l)\n if {condition}\n \
                 {form} ra=$a imm=c\n BF target=@l\n\n"
            )
        };
        let few = |condition: &str| {
            let left = without(&all, &["select branch_ne_constant"]);
            let eq = equal("few_eq", "eq", "c > 5 && c < 9", "SFEQI");
            let ne = equal("few_ne", "ne", condition, "SFNEI");
            is_unused(&format!("{left}\n\n{ne}{eq}"), "few_eq")
        };
        assert!(!few("c == 6"));
        assert!(few("c == 9"));
        Ok(())
    })
    .unwrap();
}

/// Rules that cover only the required entries are enough, and none of them can
/// be left out. `scripts/e2e.sh ISA required` compiles programs with them.
#[test]
fn only_required_rules() {
    let counts = Mutex::new(vec![]);
    std::thread::scope(|scope| {
        for (machine, _) in targets() {
            let counts = &counts;
            scope.spawn(move || {
                with_model(&machine.name, |model, _| {
                    let rules = marked(model, &text(&machine.name));
                    let small = rules.only_required(model).unwrap();
                    let list = WorkList::new(model, &small).unwrap();
                    assert_eq!(errors(&list), [""; 0], "{}", machine.name);
                    let is_optional = |s: State| {
                        let entries = list.entries.iter();
                        let entries = entries.filter(|e| e.section == Section::Optional);
                        entries.filter(|entry| entry.state == s).count()
                    };
                    let few = is_optional(State::Covered) < is_optional(State::Open);
                    assert!(few, "{}", machine.name);
                    // Leaving out more is an error. The names are enough to try it.
                    for rule in small.rules.iter().step_by(5) {
                        let mut less = small.clone();
                        less.rules.retain(|other| other.name != rule.name);
                        let open = WorkList::new(model, &less).unwrap();
                        assert!(open.errors().next().is_some(), "{}", rule.name);
                    }
                    let sizes = (small.rules.len(), rules.rules.len());
                    counts.lock().unwrap().push(sizes);
                    Ok(())
                })
                .unwrap();
            });
        }
    });
    let counts = counts.into_inner().unwrap();
    assert_eq!(counts.len(), 8);
    let is_smaller = |(small, all): &(usize, usize)| *small >= 20 && small < all;
    assert!(counts.iter().all(is_smaller), "{counts:?}");
}

/// What `vb work-list` prints.
fn print_list(isa: &str, file: &str, options: &[&str]) -> String {
    let mut command = Command::new(env!("CARGO_BIN_EXE_vb"));
    let output = command.args(["work-list", isa, file]).args(options);
    String::from_utf8(output.output().unwrap().stdout).unwrap()
}

/// The list believes a valid stored proof, and asks the prover about all other rules. The
/// stored answers here are wrong on purpose, so the list shows which one it took.
#[test]
fn only_valid_stored_proofs_count() {
    let isa = "arm7tdmi";
    // See `a_rule_must_be_safe_for_the_stack_pointer`.
    let rule = "select lower\n (add $a #c)\n if c < 0\n CMP_R rn=$a rm=$a\n \
                SUB_I_COND rd=$a -> $dst rn=$a imm=-c cond=eq\n";
    let changed = &*rule.replace("c < 0", "c < -1");
    // Only the solver can say that the result of this one may be in `sp`.
    let two = "select lower\n (add $a #c)\n if c <= -8 && c >= -200 && (c & 3) == 0\n \
               SUB_I rd=$x rn=$a imm=-c\n CMP_R rn=$x rm=$x\n \
               SUB_I_COND rd=$x -> $dst rn=$x imm=0 cond=eq\n";
    let hash_of = |text: &str| {
        let hash = with_model(isa, |model, _| {
            let set = RuleSet::parse(model, text).unwrap();
            Ok(rule_hash(model, &set.rules[0], None).unwrap())
        });
        hash.unwrap()
    };
    let proved = |stack_pointer| Answer::Proved {
        way: Way::Alone(Method::Bits),
        stack_pointer: Some(stack_pointer),
    };
    let valid = ProofFile {
        versions: with_model(isa, |model, _| versions(model)).unwrap(),
        entries: vec![Entry {
            name: "lower".into(),
            hash: hash_of(rule),
            answer: proved(StackPointer::May),
            steps: None,
            contradicted: false,
            origin: Origin::HandWritten,
        }],
    };
    let with = |change: &dyn Fn(&mut ProofFile)| {
        let mut file = valid.clone();
        change(&mut file);
        // Not with `save`, which refuses rules of two runs.
        file.to_string()
    };
    let zeros = || "0".repeat(64);
    let answered = |answer| with(&|file| file.entries[0].answer = answer);

    /// Which list the proofs must lead to.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Expected {
        AsWithoutFile,
        Covered,
        Open,
    }
    use Expected::*;
    let cases = [
        (rule, None, Open),
        (changed, None, Open),
        (two, None, Covered),
        (rule, Some(valid.to_string()), Covered),
        // Another rule with the same name.
        (changed, Some(valid.to_string()), AsWithoutFile),
        // The solver gets time for its answer also if there is a file.
        (two, Some(valid.to_string()), AsWithoutFile),
        (
            rule,
            Some(with(&|file| file.versions.prover = zeros())),
            AsWithoutFile,
        ),
        (
            rule,
            Some(with(&|file| file.versions.isa = zeros())),
            AsWithoutFile,
        ),
        (
            rule,
            Some(with(&|file| file.entries.clear())),
            AsWithoutFile,
        ),
        (rule, Some(answered(Answer::Wrong)), AsWithoutFile),
        (rule, Some(answered(Answer::Unknown)), AsWithoutFile),
        // The rule is proved, but the time ran out for the second question.
        (
            rule,
            Some(answered(proved(StackPointer::Unknown))),
            AsWithoutFile,
        ),
        // Rules of two runs. Nobody can use them, but the list still says what they cover.
        (
            rule,
            Some(with(&|file| {
                file.entries.push(file.entries[0].clone());
                file.entries[1].name = "other".into();
                file.entries[0].origin = Origin::Llm("one".into());
                file.entries[1].origin = Origin::Llm("two".into());
            })),
            AsWithoutFile,
        ),
        // A damaged file is as good as none.
        (
            rule,
            Some(valid.to_string().trim_end().into()),
            AsWithoutFile,
        ),
        // A stored "no" counts too, also if a later answer contradicted it.
        (
            two,
            Some(with(&|file| {
                file.entries[0].hash = hash_of(two);
                file.entries[0].answer = proved(StackPointer::MustNot);
                file.entries[0].contradicted = true;
            })),
            Open,
        ),
    ];
    let numbers: Vec<_> = (0..cases.len()).collect();
    // One after the other would take minutes.
    let printed = programs::in_parallel(&numbers, |number| {
        let (rules, stored, _) = &cases[*number];
        let name = format!("stored{number}.rules");
        let file = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        fs::write(&file, rules).unwrap();
        let proofs = proofs_of(&file);
        match stored {
            Some(stored) => fs::write(proofs, stored).unwrap(),
            None => drop(fs::remove_file(proofs)),
        }
        print_list(isa, file.to_str().unwrap(), &["--json"])
    });
    let is_covered = |printed: &str| {
        let list: serde_json::Value = serde_json::from_str(printed).unwrap();
        let mut entries = list["entries"].as_array().unwrap().iter();
        let entry = entries.find(|entry| entry["name"] == "adding -8 to `sp`");
        entry.unwrap()["state"] == "covered"
    };
    for ((rules, stored, expected), list) in cases.iter().zip(&printed) {
        let without = cases.iter().position(|(r, s, _)| r == rules && s.is_none());
        let is_right = match expected {
            AsWithoutFile => *list == printed[without.unwrap()],
            _ => is_covered(list) == (*expected == Covered),
        };
        assert!(
            is_right,
            "expected {expected:?} for {rules} with {stored:?}"
        );
    }
}

/// Rules can cover every entry although the generator refuses them, because one of
/// them needs a copy that no program needs.
#[test]
fn refused_rules() {
    let left = without(
        &text("arm7tdmi"),
        &[&CLEAN_COPIES[..], &["select add_late"]].concat(),
    );
    let file = concat!(env!("CARGO_TARGET_TMPDIR"), "/refused.rules");
    fs::write(file, format!("{left}\n\n{ONLY_ADDITIONS}")).unwrap();
    let reason = "rule `select_product`: `MUL_COND` changes a register that may have to be \
                  copied first, but no rule copies `r0` to `r1` without changing anything else, \
                  such as flags";
    // Both at the same time, because each needs many seconds.
    let options: [&[_]; 2] = [&[], &["--json"]];
    let printed = programs::in_parallel(&options, |options| print_list("arm7tdmi", file, options));
    let [printed, json] = &printed[..] else {
        panic!("one output for each");
    };
    assert!(printed.starts_with("arm7tdmi: rules cover 54 of 54 required"));
    let end = format!("\n`vb generate` refuses these rules: {reason}.\n");
    assert!(printed.ends_with(&end), "{printed}");
    let list: serde_json::Value = serde_json::from_str(json).unwrap();
    assert_eq!(list["refused"], reason);
}

/// What programs read, as `docs/work-list.md` describes it.
#[test]
fn json() {
    let print = |isa: &str| -> serde_json::Value {
        let printed = print_list(
            isa,
            hand_written::rule_file(isa).to_str().unwrap(),
            &["--json"],
        );
        serde_json::from_str(&printed).unwrap()
    };
    let instruction = |list: &serde_json::Value, name: &str| {
        let mut all = list["instructions"].as_array().unwrap().iter();
        let found = all.find(|i| i["name"] == name)?;
        let reason = found["reason"].as_str().unwrap().to_string();
        Some((found["is_usable"].as_bool().unwrap(), reason))
    };
    let list = print("arm7tdmi");
    assert_eq!(list["isa"], "arm7tdmi");
    assert!(list["refused"].is_null());
    let entries = list["entries"].as_array().unwrap();
    let find = |name: &str| entries.iter().find(|entry| entry["name"] == name);
    let add = find("`add`").unwrap();
    assert_eq!(add["section"], "core");
    assert_eq!(add["state"], "covered");
    assert_eq!(add["is_required"], true);
    assert_eq!(add["pattern"], "(add $a $b)");
    assert!(add["comment"].is_string() && add["problem"].is_null());
    let division = find("`divu`").unwrap();
    assert_eq!(division["section"], "optional");
    assert_eq!(division["state"], "open");
    assert_eq!(division["is_required"], false);
    assert_eq!(find("a copy of `sp`").unwrap()["section"], "frame");
    // LLVM never makes these.
    for name in ["`clmul`", "`abds`", "`abdu`"] {
        assert!(find(name).is_none(), "{name}");
    }
    let warning = &list["warnings"][0];
    assert!(warning["rule"].is_string() && warning["text"].is_string());

    // The same words as in the error if a rule uses it.
    let effect = "it has an effect that the ISA specification does not describe: it locks the \
                  memory bus between the load and the store";
    let swp = instruction(&list, "SWP").unwrap();
    assert_eq!(swp, (false, effect.into()));
    assert_eq!(instruction(&list, "ADD_R"), None);
    // Rules can use this one if they avoid both cases.
    let cases = "the manual does not define it if the divisor in rB is 0, or if it divides the \
                 smallest number by -1";
    let divide = instruction(&print("or1k"), "DIV").unwrap();
    assert_eq!(divide, (true, cases.into()));
}

/// The limit for one question to the solver is an option of every command. The
/// error names the instruction.
#[test]
fn the_time_for_a_question_can_run_out() {
    let ask = |seconds: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_vb"));
        let output = command.args(["model", "toymin", "--question-seconds"]);
        let output = output.args(seconds).output().unwrap();
        String::from_utf8(output.stderr).unwrap()
    };
    let error = ask(&["0"]);
    assert!(error.contains("ran out after 0 seconds"), "{error}");
    assert!(error.contains("whether this always holds for `"), "{error}");
    assert_eq!(ask(&["60"]), "");
    for wrong in [&[][..], &["soon"]] {
        let error = ask(wrong);
        assert!(error.contains("must be whole seconds"), "{error}");
    }
}
