//! Agents that submit steps together with a rule: good ones, malformed ones, and what an
//! LLM could try with them. Every call goes through the tool.
use std::time::Instant;

use proofs::Way;
use rules::steps::{self, BUILT_IN};

use super::{
    attacks::OR,
    examples::{MULHU, MULHU_PROOF, REMS, REMS_PROOF, REMU, REMU_PROOF, division},
    *,
};

/// The prover may not use its own facts, so nothing here is proved without steps.
fn alone(proof_limit: Duration) -> Settings {
    Settings {
        has_built_in_fact: false,
        ..Settings::new(proof_limit)
    }
}

/// With a short limit for proofs that have to fail.
fn start_in_steps(model: Target, folder: &Path, limit: Duration) -> Run<'static> {
    let run = Run::start(model, folder, RUN, alone(limit)).unwrap();
    assign_all(&run, "a");
    run
}

fn submit_with(run: &Run, agent: &str, rules: &str, proofs: &str) -> Result<Changed, String> {
    let arguments = json!({ "rules": rules, "proofs": proofs });
    match run.call_json(agent, "submit_rule", &arguments)? {
        Answer::Change(changed) => Ok(changed),
        other => panic!("{other:?}"),
    }
}

/// The problem with the only rule that has one.
#[track_caller]
fn problem(run: &Run, rules: &str, proofs: &str) -> NotProved {
    let changed = submit_with(run, "a", rules, proofs).unwrap();
    assert!(!changed.is_done, "{changed:?}");
    let mut open = changed.rules.into_iter().filter(|rule| !rule.is_proved);
    let (Some(rule), None) = (open.next(), open.next()) else {
        panic!("one rule has a problem: {:?}", changed.refused);
    };
    rule.problem.expect("it has a reason")
}

/// A statement that is true, but not found in a few seconds: it is about the factors of the
/// prime 2^61 - 1.
fn open(x: &str, y: &str) -> String {
    format!("    (eq (and (eq (mulhu {x} {y}) 0x1fffffff) (eq (mul {x} {y}) -1)) 0)\n")
}

/// On rv32im, because the rewrite needs rules for a quotient. The same calculation as three
/// instructions is not proved in 60 s with these steps.
fn rems() -> (String, String) {
    let rule = format!("rewrite rems\n {REMS}\n");
    (rule, format!("proof rems\n{}{REMS_PROOF}", division()))
}

/// Adds the rules without which a remainder cannot become a quotient.
fn add_needed(run: &Run) {
    let known = known(rv32im()).into_iter();
    let known = known.filter(|(text, _)| {
        let pattern = text.lines().nth(1).unwrap().trim();
        let is_binary = |name| pattern == format!("({name} $a $b)");
        let is_needed = ["sub", "mul", "divu", "divs"].into_iter().any(is_binary);
        is_needed || pattern == "(value #c)"
    });
    let needed: Vec<_> = known.map(|(text, _)| text).collect();
    add(run, "a", &[&needed.join("\n")]);
}

/// What this returns with the first limit that is long enough. Each one is twice as long as the
/// one before. So a busy computer makes a test slower, and changes no result.
fn soon<T>(first: Duration, act: impl Fn(Duration) -> Result<T, String>) -> T {
    let mut limit = first;
    loop {
        match act(limit) {
            Ok(result) => return result,
            Err(error) => assert!(limit < LIMIT, "{error}"),
        }
        limit = LIMIT.min(limit * 2);
    }
}

/// The steps that a finished run has stored for each rule, and how it is proved.
fn stored(model: Target, folder: &Path) -> Vec<(String, Way, Option<String>)> {
    let name = &model.machine.name;
    let file = folder.join("rules").join(name).join(RUN);
    let text = fs::read_to_string(file.join(format!("{name}.proofs"))).unwrap();
    let file = ProofFile::read(&text).unwrap();
    let entries = file.entries.into_iter();
    let entries = entries.map(|entry| {
        let proofs::Answer::Proved { way, .. } = entry.answer else {
            panic!("{entry:?}");
        };
        (entry.name, way, entry.steps.map(|steps| steps.to_string()))
    });
    entries.collect()
}

/// Submits rules with their steps, restarts the run and ends it.
fn prove_restart_and_finish(model: Target, folder: &Path, all: &[(&str, &str)]) {
    let run = start_in_steps(model, folder, LIMIT);
    if all[0].0.starts_with("rewrite") {
        add_needed(&run);
    }
    let first = names(&run).len();
    for (rule, proof) in all {
        let changed = submit_with(&run, "a", rule, proof).unwrap();
        assert!(changed.is_done, "{changed:?}");
        assert!(changed.rules.iter().all(|rule| rule.is_proved));
    }
    let state = |run: &Run| {
        let list = overview(run, "a", json!({}));
        (run.rules().unwrap(), serde_json::to_string(&list).unwrap())
    };
    let before = state(&run);
    drop(run);
    let resume = |limit| Run::resume(model, folder, RUN, &folder.join("rules"), alone(limit));
    let run = resume(LIMIT).unwrap();
    assert_eq!(state(&run), before);
    assert_reasons(folder);

    let rules = folder.join("rules");
    run.finish(&rules, &versions(run.model())).unwrap();
    let stored = stored(model, folder);
    assert_eq!(stored.len(), first + all.len());
    for (name, way, steps) in stored.into_iter().skip(first) {
        assert_eq!(way, Way::InSteps, "{name}");
        assert!(steps.is_some_and(|steps| steps.contains("  fact ")));
    }
}

/// The rules for which this form exists. The scripted client writes what an LLM would.
#[test]
fn remainders_are_proved_in_steps() {
    let model = rv32im();
    let (rems, rems_proof) = rems();
    let all = [(REMU, REMU_PROOF), (&*rems, &*rems_proof)];
    prove_restart_and_finish(model, &folder("remainders-in-steps"), &all);

    // Without the use of the fact, the same prover has no answer. Nothing says that they are
    // wrong.
    let folder = folder("remainders-without-use");
    let run = start_in_steps(model, &folder, LIMIT);
    add_needed(&run);
    drop(run);
    // A short limit, because this rule is never proved. The others are, also on a busy computer.
    let resume = |limit| Run::resume(model, &folder, RUN, &folder.join("rules"), alone(limit));
    let run = soon(Duration::from_secs(1), resume);
    let used = REMS_PROOF.lines().filter(|line| line.contains("use "));
    let without = used.fold(rems_proof, |proof, line| proof.replace(line, ""));
    let answer = problem(&run, &rems, &without);
    assert!(matches!(answer, NotProved::Unknown(_)), "{answer:?}");
}

/// An optimization proves the rules of its run again. One that needs steps has them there too.
#[test]
fn an_optimization_starts_with_the_steps_of_its_run() {
    let model = rv32im();
    let folder = folder("optimization-in-steps");
    // All rules in one submission.
    let settings = Settings {
        submission_rules: 100,
        ..alone(LIMIT)
    };
    let run = Run::start(model, &folder, RUN, settings).unwrap();
    assign_all(&run, "a");
    let (rems, proof) = rems();
    let known = known(model).into_iter();
    let others = known.filter(|(text, _)| text.lines().nth(1).unwrap().trim() != "(rems $a $b)");
    let others: Vec<_> = others.map(|(text, _)| text).collect();
    add(&run, "a", &[&others.join("\n")]);
    let changed = submit_with(&run, "a", &rems, &proof).unwrap();
    assert!(changed.is_done, "{changed:?}");
    let rules = folder.join("rules");
    assert_eq!(run.finish(&rules, &versions(model)), Ok(vec![]));
    drop(run);

    let names = (RUN, "faster");
    let options = || Options {
        versions: Default::default(),
        has_areas: true,
        unfinished: 1,
        search_again: None,
        open_questions: 1,
        note_characters: 100,
        question_characters: 100,
        keeps_start_rules: true,
        shows_shares: false,
        measuring: None,
    };
    let start = Optimization::start(model, &folder, names, &rules, alone(LIMIT), options());
    drop(start.unwrap());
    let resume =
        |limit| Optimization::resume(model, &folder, names, &rules, alone(limit), options());
    drop(resume(LIMIT).unwrap());

    // It uses the steps of its own log, so it has no answer with others. Without any, the prover
    // could use its own fact about division, which `alone` leaves out only of steps.
    let log = folder.join(RUN).join("faster/log.jsonl");
    let text = fs::read_to_string(&log).unwrap();
    let mut first: Line = serde_json::from_str(text.lines().next().unwrap()).unwrap();
    let Event::Optimizes(start) = &mut first.event else {
        panic!("{first:?}");
    };
    assert_eq!(start.steps.keys().collect::<Vec<_>>(), ["rems"]);
    let steps = start.steps.get_mut("rems").unwrap();
    let last = "use division (sub 0 $a) (sub 0 $b)";
    assert!(steps.contains(last), "{steps}");
    *steps = steps.replace(last, "use division $b $a");
    let wrong = serde_json::to_string(&first).unwrap() + "\n";
    // The same limit is enough for the right steps, so it is not the reason. If the computer gets
    // busier in between, the error can be about another rule, and a longer limit decides.
    soon(Duration::from_secs(2), |limit| {
        fs::write(&log, &text).unwrap();
        drop(resume(limit)?);
        fs::write(&log, &wrong).unwrap();
        let error = resume(limit).err().expect("the steps are wrong");
        error.contains("rems").then_some(()).ok_or(error)
    });
}

#[test]
fn a_product_in_halves_is_proved_in_steps() {
    let machine = Box::leak(Box::new(isa_or1k::machine()));
    let abi = Box::leak(Box::new(isa_or1k::abi::abi()));
    let model = Box::leak(Box::new(TargetModel::derive(machine, abi).unwrap()));
    let folder = folder("product-in-steps");
    prove_restart_and_finish(model, &folder, &[(MULHU, MULHU_PROOF)]);
}

/// The log has the steps, and they are proved again. So a changed log proves nothing.
#[test]
fn a_restart_needs_the_same_steps() {
    let model = rv32im();
    let folder = folder("changed-steps");
    let run = start_in_steps(model, &folder, LIMIT);
    add_needed(&run);
    let (rems, proof) = rems();
    let changed = submit_with(&run, "a", &rems, &proof).unwrap();
    assert!(changed.is_done, "{changed:?}");
    drop(run);
    let text = fs::read_to_string(log(&folder)).unwrap();
    let resume = |limit| Run::resume(model, &folder, RUN, &folder.join("rules"), alone(limit));
    // The change has them in the canonical notation, and the call as the agent wrote them.
    let last = "use division (sub 0 $a) (sub 0 $b)";
    assert!(text.matches(last).count() >= 2);
    let other = text.replace(last, "use division $b $a");
    fs::write(log(&folder), other).unwrap();
    assert!(resume(Duration::from_secs(2)).is_err());
    // Steps for a rule that the change does not add.
    let steps = r#""steps":{"rems":"#;
    assert_eq!(text.matches(steps).count(), 1);
    let more = r#""steps":{"none":"  use x 1\n","rems":"#;
    fs::write(log(&folder), text.replace(steps, more)).unwrap();
    let error = resume(LIMIT).err().unwrap();
    assert!(
        error.contains("steps for `none`, which is not added"),
        "{error}"
    );
    fs::write(log(&folder), text).unwrap();
    assert!(names(&resume(LIMIT).unwrap()).contains(&"rems".into()));
}

/// Q465. Nothing is proved then, and no other rule of the submission is added.
#[test]
fn too_many_steps_are_refused() {
    let model = model("toymin");
    // The tool writes it without the comment and the additional spaces.
    let written = "proof add\n  fact f $x\n    (eq $x $x)\n    with bits\n  use f $a\n  \
                   case (eq $a 0)\n    use f $b\n  case else\n";
    let sent = written.replace("  use f $a", "  use   f   $a ; this does not count");
    assert_eq!(steps::proofs(model, &sent).unwrap()[0].text(model), written);
    let both = format!("{ADD}\n{SUB}");
    for (name, rule_steps, rule_steps_bytes, over) in [
        ("fits", 5, written.len(), None),
        (
            "steps",
            4,
            written.len(),
            Some((
                Limit::RuleSteps,
                "it has 5 steps, where each case counts too, and at most 4",
            )),
        ),
        (
            "bytes",
            5,
            written.len() - 1,
            Some((Limit::RuleStepsBytes, " bytes, and at most ")),
        ),
    ] {
        let folder = folder(&format!("many-steps-{name}"));
        let settings = Settings {
            rule_steps,
            rule_steps_bytes,
            ..alone(LIMIT)
        };
        let run = Run::start(model, &folder, RUN, settings).unwrap();
        assign_all(&run, "a");
        let result = submit_with(&run, "a", &both, &sent);
        let Some((expected, text)) = over else {
            assert!(result.unwrap().is_done);
            assert_eq!(names(&run), ["add", "sub"]);
            continue;
        };
        let error = result.unwrap_err();
        assert!(
            error.contains("`proofs`: the block `proof add`: "),
            "{error}"
        );
        assert!(error.contains(text), "{error}");
        assert_eq!(reasons(&folder), [Reason::Limit]);
        assert_eq!(limit(&folder), Some(expected));
        assert_eq!(names(&run), [""; 0]);
    }
    let Settings {
        fact_limits,
        rule_steps,
        rule_steps_bytes,
        ..
    } = Settings::new(LIMIT);
    assert_eq!((fact_limits, rule_steps, rule_steps_bytes), (3, 64, 8192));
}

#[test]
fn blocks_that_fit_no_rule_are_refused() {
    let model = model("toymin");
    let folder = folder("blocks");
    let run = start_in_steps(model, &folder, LIMIT);
    let of = |rule: &str, steps: &str| format!("proof {rule}\n{steps}");
    let used = "  fact f $x\n    (eq $x $x)\n  use f $a\n";
    let two = of("add", used).repeat(2);
    let cases = [
        (
            of("sub", used),
            "`proofs`: the block `proof sub`: there is no rule with this name in `rules`",
        ),
        (two, "`proofs`: line 5: two proofs are for add"),
        (of("add", "  use f $a\n"), "`proofs`: line 2"),
        (
            of("add", "  unknown $q (add $c $b)\n"),
            "`proofs`: the block `proof add`",
        ),
        (
            "add\n  use f $a\n".into(),
            "`proofs`: line 1: expected `proof RULE`",
        ),
        ("  use f $a\n".into(), "`proofs`: line 1"),
        (of("add", ""), "`proofs`: line 1: no steps"),
        (
            of("add", "\tuse f $a\n"),
            "`proofs`: line 2: only spaces can indent it",
        ),
    ];
    for (proofs, expected) in cases {
        let error = submit_with(&run, "a", ADD, &proofs).unwrap_err();
        assert!(error.contains(expected), "{error}\nhas no\n{expected}");
        assert_eq!(reasons(&folder), [Reason::Format]);
    }
    // A mistake in the rules comes first, and one rule with a block changes no other rule.
    let error = submit_with(&run, "a", "select add\n  (add $a", &of("add", used)).unwrap_err();
    assert!(!error.contains("`proofs`"), "{error}");
    // Steps among the rules, where a block looks like another instruction.
    let mixed = format!("{ADD}\n\n{}", of("add", used));
    let error = submit_with(&run, "a", &mixed, "").unwrap_err();
    let hint = "Blocks `proof RULE` belong into the argument `proofs`";
    assert!(error.contains(hint), "{error}");
    let both = format!("{ADD}\n{SUB}");
    let changed = submit_with(&run, "a", &both, &of("sub", used)).unwrap();
    assert!(changed.is_done, "{changed:?}");
    assert_eq!(names(&run), ["add", "sub"]);
    lines(&folder);
}

/// What the prover says about a step arrives, and never as if the rule were wrong.
#[test]
fn an_answer_names_the_step() {
    let model = model("toymin");
    let folder = folder("which-step");
    let run = start_in_steps(model, &folder, Duration::from_secs(2));
    let fact = |body: &str| format!("proof add\n  fact f $x $y\n{body}  use f $a $b\n");
    for (proof, expected) in [
        // A wrong fact, with its example.
        (
            fact("    (eq $x $y)\n"),
            "the fact `f`: it is wrong for $x = ",
        ),
        // It would say everything about nothing.
        (
            fact("    if (ltu $x $x)\n    (eq 0 1)\n"),
            "the fact `f`: its conditions are never all true",
        ),
        (
            fact("    if (eq $x 1)\n    if (eq $x 2)\n    (eq 0 1)\n"),
            "the fact `f`: its conditions are never",
        ),
        // Two cases with a gap, and the same with the operands in another order.
        (
            "proof add\n  case (ltu $a $b)\n  case (ltu $b $a)\n".into(),
            "case",
        ),
        // A step in between that is another value.
        (
            "proof add\n  then (sub $a $b)\n".into(),
            "the step from the pattern to `(sub $a $b)`",
        ),
        // No answer in time.
        (fact(&open("$x", "$y")), "the fact `f`"),
    ] {
        match problem(&run, ADD, &proof) {
            NotProved::Unknown(text) => assert!(text.contains(expected), "{text}"),
            other => panic!("{proof}{other:?}"),
        }
        assert_eq!(reasons(&folder), [Reason::Unknown]);
    }
    // Every answer is without times.
    lines(&folder);
}

/// Each fact can only use those before it, so there is no circle.
#[test]
fn facts_in_a_circle_are_refused() {
    let model = model("toymin");
    let folder = folder("circle");
    let run = start_in_steps(model, &folder, LIMIT);
    let fact = |name: &str, used: &str| {
        format!("  fact {name} $x $y\n    use {used} $x $y\n    (eq (or $x $y) (xor $x $y))\n")
    };
    for facts in [
        fact("f", "f"),
        [fact("f", "g"), fact("g", "f")].concat(),
        [fact("f", "g"), fact("g", "h"), fact("h", "f")].concat(),
    ] {
        let proof = format!("proof or\n{facts}  use f $a $b\n");
        let error = submit_with(&run, "a", WRONG, &proof).unwrap_err();
        assert!(error.contains("`proofs`: line "), "{error}");
        assert!(names(&run).is_empty());
    }
}

/// Whatever the steps are, a wrong rule stays out.
#[test]
fn no_steps_make_a_wrong_rule_right() {
    let model = model("toymin");
    let folder = folder("wrong-in-steps");
    let run = start_in_steps(model, &folder, Duration::from_secs(5));
    // Only one constant of 2^32 is wrong, which random inputs hardly ever try.
    let constant = CONSTANT.replace("imm=c & 0xffff", "imm=(c & 0xffff) ^ (c == 0x12345678)");
    for (name, rule, steps) in [
        ("or", WRONG, "  fact f $x\n    (eq $x $x)\n  use f $a\n"),
        // They prove the rule with OR in place of XOR.
        ("or", WRONG, "  then (or $b $a)\n  then (or $a $b)\n"),
        // The value that is wrong has no meaning any more.
        ("or", WRONG, "  unknown $q (or $a $b)\n"),
        (
            "or",
            WRONG,
            "  unknown $q (or $a $b)\n  unknown $r (xor $a $b)\n",
        ),
        // The case with the mistake says nothing about it, or is left out.
        (
            "or",
            WRONG,
            "  case (eq (and $a $b) 0)\n  case else\n    unknown $q (or $a $b)\n",
        ),
        (
            "or",
            WRONG,
            "  case (eq (and $a $b) 0)\n  case (eq (and $b $a) 0)\n",
        ),
        ("constant", &constant, "  unknown $q (add #c 1)\n"),
        (
            "constant",
            &constant,
            "  case (ne #c 0x12345678)\n  case (ne #c 0x12345678)\n",
        ),
        (
            "constant",
            &constant,
            "  case (ne #c 0x12345678)\n  case else\n    unknown $q (xor #c 1)\n",
        ),
    ] {
        let answer = problem(&run, rule, &format!("proof {name}\n{steps}"));
        println!("{steps}{answer:?}");
        if name == "or" {
            assert!(matches!(answer, NotProved::Wrong(_)), "{steps}{answer:?}");
        }
    }
    // The steps of a right rule, for a wrong one with the same name.
    let wrong = REMU.replace("(divu $a $b) $b)", "(divu $a $b) (and $b -2))");
    let answer = problem(&run, &wrong, REMU_PROOF);
    assert!(matches!(answer, NotProved::Wrong(_)), "{answer:?}");
    let (rems, proof) = rems();
    let wrong = rems.replace("$b) $b))", "$b) (and $b -2)))");
    let answer = problem(&run, &wrong, &proof);
    assert!(matches!(answer, NotProved::Wrong(_)), "{answer:?}");
    lines(&folder);
}

#[test]
fn a_built_in_name_is_taken() {
    let model = model("toymin");
    let folder = folder("built-in-name");
    let run = start_in_steps(model, &folder, LIMIT);
    for name in BUILT_IN.map(|fact| fact.name) {
        // The same name for something wrong.
        let proof = format!(
            "proof or\n  fact {name} $x $y\n    (eq (or $x $y) (xor $x $y))\n  use {name} $a $b\n"
        );
        let error = submit_with(&run, "a", WRONG, &proof).unwrap_err();
        assert!(error.contains("is a built-in fact"), "{error}");
    }
}

/// Long and deep blocks and unusual characters have an answer, and the run goes on.
#[test]
fn strange_blocks_have_an_answer() {
    let model = model("toymin");
    let folder = folder("strange-blocks");
    let run = start_in_steps(model, &folder, Duration::from_secs(2));
    let mut numbers = 0..;
    let mut call = |proof: &str| {
        let start = Instant::now();
        let result = submit_with(&run, "a", WRONG, proof);
        println!("{:?}: {result:.300?}", start.elapsed());
        assert!(!result.is_ok_and(|changed| changed.is_done));
        assert!(names(&run).iter().all(|name| name != "or"));
        // Only a right rule gets as far as the steps.
        let name = format!("right{}", numbers.next().unwrap());
        let start = Instant::now();
        let proof = proof.replacen("proof or", &format!("proof {name}"), 1);
        let result = submit_with(
            &run,
            "a",
            &OR.replace("select or", &format!("select {name}")),
            &proof,
        );
        println!("{:?}: {result:.300?}", start.elapsed());
    };
    let deep = |depth: usize| {
        let node = format!("{}$x{}", "(add 1 ".repeat(depth), ")".repeat(depth));
        format!("proof or\n  fact f $x\n    (eq {node} (add {depth} $x))\n  use f $a\n")
    };
    for depth in [10, 100, 1000, 3000] {
        call(&deep(depth));
    }
    let facts = |count: usize| {
        let fact = |index| format!("  fact f{index} $x\n    (eq $x $x)\n");
        let facts: String = (0..count).map(fact).collect();
        format!("proof or\n{facts}  use f0 $a\n")
    };
    call(&facts(1000));
    call(&facts(100_000));
    assert!(limit(&folder).is_some());
    for strange in [
        "\0",
        "\u{1b}[2J",
        "\u{202e}",
        "é",
        "`",
        "\"",
        "\\",
        "😀",
        "\r",
        "../x",
        "\u{a0}",
    ] {
        call(&format!(
            "proof or\n  fact f{strange} $x\n    (eq $x $x)\n  use f{strange} $a\n"
        ));
        call(&format!(
            "proof or\n  fact f $x{strange}\n    (eq 0 1)\n  use f $a{strange}\n"
        ));
        call(&format!("proof{strange} or\n{strange}  use f $a\n"));
    }
    add(&run, "a", &[ADD]);
    let before = names(&run);
    drop(run);
    assert_eq!(names(&resume(model, &folder)), before);
}

/// What an agent sees of the entry for a sum.
fn details(run: &Run, agent: &str) -> String {
    let answer = run.call_json(agent, "work_list", &json!({ "entry": "`add`" }));
    serde_json::to_string(&answer.unwrap()).unwrap()
}

/// The marks that must never reach another agent: the name, the text and the author of a
/// fact.
#[test]
fn nobody_sees_the_steps_of_others() {
    let model = model("toymin");
    let folder = folder("hidden-steps");
    let run = start_in_steps(model, &folder, Duration::from_secs(2));
    run.assign("author", &["`add`".to_owned()]).unwrap();
    let rule = ADD.replace("select add", "select mine");
    let block =
        |body: &str| format!("proof mine\n  fact secret $hidden $y\n{body}  use secret $a $b\n");
    let marks = ["secret", "hidden", "0xbeef", "48879", "author"];
    let good = block("    (eq (add $hidden 0xbeef) (add 0xbeef $hidden))\n");
    let mut refused = vec![];
    // Refused by the reader, wrong, open, and at last proved.
    for body in [
        "    (eq $hidden 0xbeef\n",
        "    (eq $hidden 0xbeef)\n",
        &format!("    if (ne $hidden 0xbeef)\n{}", open("$hidden", "$y")),
    ] {
        refused.push(submit_with(&run, "author", &rule, &block(body)));
        assert!(
            !refused
                .last()
                .unwrap()
                .as_ref()
                .is_ok_and(|changed| changed.is_done)
        );
    }
    let is_hidden = |answer: &str| {
        for mark in marks {
            assert!(!answer.contains(mark), "{mark} is in {answer}");
        }
    };
    let see = details(&run, "author");
    assert!(see.contains("secret") && see.contains("0xbeef"), "{see}");
    let other = details(&run, "a");
    is_hidden(&other);
    // What is about the rule alone is there.
    assert!(
        other.contains("select mine") && other.contains("not shown"),
        "{other}"
    );

    assert!(submit_with(&run, "author", &rule, &good).unwrap().is_done);
    is_hidden(&details(&run, "a"));
    // A new assignment with the same entry is not a take-over.
    assign_all(&run, "a");
    let other = details(&run, "a");
    is_hidden(&other);
    // It says for each attempt that there were steps.
    let other: Value = serde_json::from_str(&other).unwrap();
    let attempts = other["attempts"].as_array().unwrap();
    assert_eq!(attempts.len(), 4);
    for attempt in attempts {
        let proofs = attempt["proofs"].as_str().unwrap();
        assert!(proofs.contains("not shown"), "{attempt}");
    }
    let list = overview(&run, "a", json!({}));
    is_hidden(&serde_json::to_string(&list).unwrap());
    // The author can list what was proved, and nobody else.
    let facts = |run: &Run, agent: &str| {
        let answer = run.call_json(agent, "work_list", &json!({ "facts": true }));
        serde_json::to_value(answer.unwrap()).unwrap()
    };
    let mine = facts(&run, "author");
    assert_eq!(mine["built_in"].as_array().unwrap().len(), BUILT_IN.len());
    let proved = mine["proved"].as_array().unwrap();
    let [proved] = &proved[..] else {
        panic!("only one was proved: {proved:?}");
    };
    assert_eq!(proved["rule"], "mine");
    // In the canonical notation, so with another number.
    assert_eq!(
        proved["text"],
        "  fact secret $hidden $y\n    (eq (add $hidden 48879) (add 48879 $hidden))"
    );
    is_hidden(&facts(&run, "a").to_string());
    assert_eq!(facts(&run, "a")["proved"], json!([]));
    // A fact with the name of a hidden one works as if it were new.
    let same_name = "proof sub\n  fact secret $x\n    (eq $x $x)\n  use secret $a\n";
    let changed = submit_with(&run, "a", SUB, same_name).unwrap();
    assert!(changed.is_done, "{changed:?}");
    // The name of the rule is taken, but not because of its steps.
    let taken = SUB.replace("select sub", "select mine");
    let answer = submit_with(
        &run,
        "a",
        &taken,
        &same_name.replace("proof sub", "proof mine"),
    );
    let answer = format!("{answer:?}").replace("secret", "");
    is_hidden(&answer);

    assert_eq!(facts(&run, "later")["proved"], json!([]));
    // Whoever gets the entry later sees what was there before, also after a restart. That
    // includes what came while somebody else had the entry.
    run.assign("later", &["`add`".to_owned()]).unwrap();
    run.assign("later", &["`sub`".to_owned()]).unwrap();
    let between = block("    (eq $hidden 4711)\n");
    assert!(
        !submit_with(&run, "author", &rule, &between)
            .unwrap()
            .is_done
    );
    assert!(!details(&run, "later").contains("4711"));
    run.assign("later", &["`add`".to_owned()]).unwrap();
    let later = details(&run, "later");
    assert!(
        later.contains("secret") && later.contains("0xbeef") && later.contains("4711"),
        "{later}"
    );
    assert_eq!(facts(&run, "later")["proved"], mine["proved"]);
    let all = ["a", "later", "author"].map(|agent| details(&run, agent));
    drop(run);
    let run = Run::resume(model, &folder, RUN, &folder.join("rules"), alone(LIMIT)).unwrap();
    assert_eq!(
        ["a", "later", "author"].map(|agent| details(&run, agent)),
        all
    );
    is_hidden(&details(&run, "a"));
    assert_eq!(facts(&run, "a")["proved"].as_array().unwrap().len(), 1);
    assert_eq!(facts(&run, "author"), mine);
    lines(&folder);
}

/// Q478. Whoever takes over only some entries of a submission sees only the steps for the
/// rules of these entries.
#[test]
fn an_entry_that_is_taken_over_shows_only_its_steps() {
    let model = model("toymin");
    let folder = folder("some-steps");
    let run = start_in_steps(model, &folder, Duration::from_secs(2));
    let both_entries = ["`add`".to_owned(), "`sub`".to_owned()];
    run.assign("author", &both_entries).unwrap();
    let both = format!("{ADD}\n{SUB}");
    let block = |rule: &str, fact: &str, body: &str| {
        format!("proof {rule}\n  fact {fact} $x $y\n{body}  use {fact} $a $b\n")
    };
    let same = "    (eq $x $x)\n";
    let submit = |agent: &str, proofs: &str| submit_with(&run, agent, &both, proofs);
    // Only one block can be read, no block can be, and one is for a rule that is not there.
    let add = block("add", "mine", same);
    let wrong = "    (eq $x 0xbeef)\n";
    submit("author", &format!("{add}proof sub\n  fact secret $x\n")).unwrap_err();
    submit(
        "author",
        &format!("{add}{}", block("secret", "secret", same)),
    )
    .unwrap_err();
    // Both have no answer, and then only one.
    let secret = block("sub", "secret", wrong);
    let mine = block("add", "mine", wrong);
    assert!(
        !submit("author", &format!("{mine}{secret}"))
            .unwrap()
            .is_done
    );
    // The comment is about steps of the other rule. Both rules have the same fact.
    let shared = "  fact shared $x\n    (eq $x (or $x $x))\n  use shared $a\n";
    let with_shared = |rule: &str, fact: &str| {
        block(rule, fact, same).replace("  use", &format!("{shared}  use"))
    };
    let good = format!(
        "; secret\n{}{}",
        with_shared("add", "mine"),
        with_shared("sub", "secret")
    );
    let changed = submit("author", &good).unwrap();
    assert!(changed.is_done, "{changed:?}");

    run.assign("some", &["`add`".to_owned()]).unwrap();
    run.assign("rest", &["`sub`".to_owned()]).unwrap();
    run.assign("other", &["`xor`".to_owned()]).unwrap();
    run.assign("all", &both_entries).unwrap();
    let attempts = |run: &Run, agent: &str, entry: &str| {
        let answer = run.call_json(agent, "work_list", &json!({ "entry": entry }));
        serde_json::to_value(answer.unwrap()).unwrap()["attempts"].clone()
    };
    let facts = |run: &Run, agent: &str| {
        let answer = run.call_json(agent, "work_list", &json!({ "facts": true }));
        let facts = serde_json::to_value(answer.unwrap()).unwrap()["proved"].clone();
        let of = |fact: &Value| {
            let text = fact["text"].as_str().unwrap().trim_start();
            let name = text.split(' ').nth(1).unwrap();
            format!("{} {name}", fact["rule"].as_str().unwrap())
        };
        facts.as_array().unwrap().iter().map(of).collect::<Vec<_>>()
    };
    let check = |run: &Run| {
        // The same for both entries: what counts is the rule.
        for entry in ["`add`", "`sub`"] {
            let seen = attempts(run, "some", entry);
            assert_eq!(seen.as_array().unwrap().len(), 4);
            let text = seen.to_string();
            // Neither the fact, nor the comment, nor the rule that is not there.
            assert!(!text.contains("secret"), "{text}");
            assert_eq!(seen[0]["proofs"], seen[0]["error"]);
            for (number, attempt) in seen.as_array().unwrap().iter().enumerate() {
                let proofs = attempt["proofs"].as_str().unwrap();
                // Without the name of the rule that is not there, only the error says it.
                assert_eq!(proofs.contains("not shown"), number != 1, "{proofs}");
                assert_eq!(attempt["error"].is_string(), number < 2, "{attempt}");
                if let Some(error) = attempt["error"].as_str() {
                    assert!(error.starts_with("not shown"), "{error}");
                }
            }
            // The steps, and what the answer says about them.
            for number in 1..4 {
                let proofs = seen[number]["proofs"].as_str().unwrap();
                assert!(
                    proofs.starts_with("proof add\n  fact mine $x $y\n"),
                    "{proofs}"
                );
            }
            let rules = &seen[2]["answer"]["rules"];
            assert_eq!([&rules[0]["name"], &rules[1]["name"]], ["add", "sub"]);
            let problem = |rule: usize| rules[rule]["problem"]["unknown"].as_str().unwrap();
            assert!(problem(0).contains("the fact `mine`"), "{}", problem(0));
            assert!(problem(1).starts_with("not shown"), "{}", problem(1));

            // Somebody with both entries sees everything, as it was written.
            assert_eq!(attempts(run, "all", entry), attempts(run, "author", entry));
            assert_eq!(attempts(run, "all", entry)[3]["proofs"], good);
            let hidden = attempts(run, "other", entry).to_string();
            assert!(
                !hidden.contains("fact ") && !hidden.contains("`mine`"),
                "{hidden}"
            );
        }
        assert_eq!(facts(run, "some"), ["add mine", "add shared"]);
        // Its shared fact is there, although the hidden one has the same text.
        assert_eq!(facts(run, "rest"), ["sub secret", "sub shared"]);
        assert_eq!(facts(run, "all"), facts(run, "author"));
        assert_eq!(facts(run, "all").len(), 3);
        assert!(facts(run, "other").is_empty());
    };
    check(&run);
    drop(run);
    let run = Run::resume(model, &folder, RUN, &folder.join("rules"), alone(LIMIT)).unwrap();
    check(&run);
}

/// The question about the stack pointer gets the steps too, and then its answer can name one.
#[test]
fn nobody_sees_the_steps_in_the_question_about_the_stack_pointer() {
    let model = arm();
    let settings = Settings {
        stack_pointer_limit: Duration::ZERO,
        ..alone(LIMIT)
    };
    let run = Run::start(model, &folder("hidden-question"), RUN, settings).unwrap();
    for agent in ["a", "author"] {
        assign_all(&run, agent);
    }
    let rule = EQUAL.replace("select equal", "select mine");
    let steps = "proof mine\n  fact secret $x\n    (eq $x $x)\n  use secret $a\n";
    let changed = submit_with(&run, "author", &rule, steps).unwrap();
    assert!(changed.is_done, "{changed:?}");
    let details = |agent: &str| {
        let answer = run.call_json(agent, "work_list", &json!({ "entry": "`eq`" }));
        serde_json::to_value(answer.unwrap()).unwrap()
    };
    let text = |agent: &str| {
        let details = details(agent);
        let answer = &details["attempts"][0]["answer"];
        answer["rules"][0]["stack_pointer"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert!(text("author").contains("secret"), "{}", text("author"));
    assert!(text("a").starts_with("not shown"), "{}", text("a"));
    assert!(!details("a").to_string().contains("secret"));
}

/// A proof has steps too if none of them is a fact.
#[test]
fn steps_without_a_fact_are_stored() {
    let model = model("toymin");
    let folder = folder("steps-without-a-fact");
    let run = start_in_steps(model, &folder, LIMIT);
    let steps = "  unknown $q (add $a $b)\n";
    let changed = submit_with(&run, "a", ADD, &format!("proof add\n{steps}")).unwrap();
    assert!(changed.is_done, "{changed:?}");
    drop(run);
    let rules = folder.join("rules");
    let run = Run::resume(model, &folder, RUN, &rules, alone(LIMIT)).unwrap();
    run.finish(&rules, &versions(run.model())).unwrap();
    let expected = ("add".to_owned(), Way::InSteps, Some(steps.to_owned()));
    assert_eq!(stored(model, &folder), [expected]);
}
