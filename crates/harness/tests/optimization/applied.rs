//! The real compiler applies an accepted `combine` rule, without an LLM.
use harness::{Compiler, Measuring};
use programs::measure::{Arithmetic, Group, List, Program};

use super::{
    accepting::accept,
    measuring::{Test, machine_number, numbers},
    *,
};

/// LLVM does not know this one. It needs 4 instructions before, and 1 after.
const SUM: &str = "combine sum\n  (sub (shl (or $a $b) 1) (xor $a $b))\n  (add $a $b)";
const SOURCE: &str = "
__attribute__((noinline)) static unsigned sum(unsigned a, unsigned b) {
    return ((a | b) << 1) - (a ^ b);
}

int main(void) {
    volatile unsigned a = 0x87654321;
    for (unsigned i = 0; i < 100; i++)
        if (sum(a, i) != 0x87654321 + i)
            return 1;
    return 0;
}
";

/// It is proved, measured and accepted, and the next submission is compared with it. Its last
/// instruction for the addition comes from a `select` rule.
#[test]
#[ignore = "builds LLVM, on the server: cargo test -p harness --test optimization -- --ignored"]
fn real_llvm_applies_an_accepted_combine_rule() {
    let mut test = Test::new("real-llvm");
    let source = test.folder.join("sum.c");
    fs::write(&source, SOURCE).unwrap();
    let program = Program {
        name: "sum".into(),
        files: vec![source],
        clang: vec![],
        linker: vec![],
        expected: Ok(vec![]),
        options: sim::Options::steps(1_000_000),
    };
    let group = Group {
        name: "sums".into(),
        arithmetic: Arithmetic::Integer,
        programs: vec![program],
    };
    let number = machine_number(model("toymin").abi.elf.machine);
    test.options.measuring = Some(Measuring {
        compiler: Compiler::of_run(&test.folder, "test-of-combine", number).unwrap(),
        list: List {
            groups: vec![group],
            others: vec![],
        },
        left_out: vec![],
    });
    let run = test.start();
    let measured = |rules: &str, number: u64| {
        submit(&run, "a", rules, json!([])).unwrap();
        // This also waits for LLVM, so it can take many minutes.
        loop {
            while run.work().unwrap() {}
            let shown = show(&run, "a", number);
            match shown["state"].as_str().unwrap() {
                "measured" => break,
                "refused" | "not_measured" | "not_worthwhile_yet" => {
                    panic!("{shown} {:?}", test.failures())
                }
                _ => thread::sleep(Duration::from_millis(100)),
            }
        }
    };
    measured(SUM, 1);
    let first = test.compared().remove(0);
    println!("{:?}", first.programs);
    for [old, new] in &first.programs[0].levels {
        let [(old, _), (new, _)] = [old, new].map(numbers);
        // 100 calls with 3 instructions less.
        assert!(old >= new + 300, "{old} {new}");
    }
    let answer = accept(&run, "a", 1).unwrap();
    assert_eq!(answer["is_accepted"], true, "{answer}");
    assert_eq!(answer["rules"], json!([{ "name": "sum", "number": 1 }]));

    // The compiler with the accepted rules has it now.
    measured(SUB_ADD, 2);
    let second = test.compared().remove(1);
    for ([_, new], [old, _]) in first.programs[0]
        .levels
        .iter()
        .zip(&second.programs[0].levels)
    {
        assert_eq!(new, old);
    }
    assert_eq!(test.failures(), [""; 0]);
}
