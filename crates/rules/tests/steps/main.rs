//! Proofs in steps, and what must never happen with them.
mod built_in;
#[path = "../common/mod.rs"]
mod common;
mod decide;
mod examples;
mod facts;
mod text;
mod then;
mod unknown;

use std::time::{Duration, Instant};

use prover::{Answer, InSteps, StepSettings, solve_in_steps};
use rules::{
    RuleSet,
    steps::{self, Proof},
    test::About,
};

use common::{LIMIT, Target, Toy};
use examples::{MULHU, MULHU_PROOF, REMU, REMU_PROOF};

fn or1k() -> Toy {
    (isa_or1k::machine(), isa_or1k::abi::abi())
}

fn riscv() -> Toy {
    (isa_riscv::machine(), isa_riscv::abi::ilp32())
}

/// Proves one rule with the steps for it, without the built-in fact about division.
/// `change` can break the steps in a way that the reader would refuse.
#[track_caller]
fn prove_changed(
    target: impl Target,
    rule: &str,
    proof: &str,
    limit: Duration,
    change: impl FnOnce(&mut Proof),
) -> Result<InSteps, String> {
    let (text, steps) = (rule, proof);
    target.with(|model| {
        let set = RuleSet::parse(model, rule).expect(rule);
        let mut proofs = steps::proofs(model, proof).expect(proof);
        let ([rule], [proof]) = (&set.rules[..], &mut proofs[..]) else {
            panic!("one rule at a time: {rule}");
        };
        change(proof);
        let start = Instant::now();
        let settings = StepSettings::with_built_in_fact(false);
        let result = solve_in_steps(model, rule, About::Rule, proof, settings, limit);
        // Only a test that fails shows this.
        println!("{text}\n{steps}\n{result:?} after {:?}\n", start.elapsed());
        result
    })
}

#[track_caller]
fn prove(target: impl Target, rule: &str, proof: &str) -> Answer {
    let result = prove_changed(target, rule, proof, LIMIT, |_| {});
    result.expect(rule).answer
}

/// The answer is unknown, with this text for both people and agents.
#[track_caller]
fn is_unknown(answer: &Answer, expected: &str) {
    let Answer::Unknown(open) = answer else {
        panic!("{answer:?} should be unknown");
    };
    for text in [&open.reason, &open.for_agents] {
        assert!(text.contains(expected), "{text} has no {expected}");
    }
}

#[track_caller]
fn is_wrong(answer: &Answer, expected: &str) {
    let Answer::Wrong(example) = answer else {
        panic!("{answer:?} should be wrong");
    };
    assert!(example.contains(expected), "{example} has no {expected}");
}
