use std::process::{Command, Output};

fn vb(arguments: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_vb"));
    command.args(arguments).output().unwrap()
}

#[test]
fn prints_the_same_model_every_time() {
    let [first, second] = [(); 2].map(|()| vb(&["model", "or1k"]));
    assert!(first.status.success());
    assert!(first.stdout.starts_with(b"target VBOr1k, triple vbor1k\n"));
    assert_eq!(first.stdout, second.stdout);
}

#[test]
fn rejects_wrong_arguments() {
    for (arguments, message) in [
        (&["model", "z80"][..], "unknown ISA z80"),
        (&["model"], "usage"),
        (&["build", "or1k"], "usage"),
        (&[], "usage"),
    ] {
        let output = vb(arguments);
        assert!(!output.status.success() && output.stdout.is_empty());
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(error.contains(message), "{error}");
    }
}
