use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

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
fn generates_only_what_changed() {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join("generated");
    let _ = fs::remove_dir_all(&directory);
    let generate = || {
        let output = vb(&["generate", directory.to_str().unwrap(), "or1k", "toymin"]);
        assert!(output.status.success(), "{output:?}");
    };
    generate();
    let [table, changed] = ["Forms.inc", "Forms.h"].map(|name| {
        let path = directory.join("VBOr1k/MCTargetDesc").join(name);
        (fs::read(&path).unwrap(), path)
    });
    assert!(directory.join("VBToymin/MCTargetDesc/Forms.inc").exists());
    let time = |path| fs::metadata(path).unwrap().modified().unwrap();
    let before = time(&table.1);
    fs::write(&changed.1, "changed").unwrap();
    let stale = directory.join("VBOr1k/Old/stale.cpp");
    fs::create_dir_all(stale.parent().unwrap()).unwrap();
    fs::write(&stale, "").unwrap();
    generate();
    assert_eq!(time(&table.1), before);
    assert_eq!(fs::read(&changed.1).unwrap(), changed.0);
    assert!(!stale.exists());
}

#[test]
fn rejects_wrong_arguments() {
    for (arguments, message) in [
        (&["model", "z80"][..], "unknown ISA z80"),
        (&["model"], "usage"),
        (&["generate", "directory"], "usage"),
        (&["build", "or1k"], "usage"),
        (&[], "usage"),
    ] {
        let output = vb(arguments);
        assert!(!output.status.success() && output.stdout.is_empty());
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(error.contains(message), "{error}");
    }
}

/// Every target has a complete set of rules that pass random tests.
#[test]
fn stand_in_rules_are_complete() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/unproved-rules");
    let expected = Path::new(env!("CARGO_MANIFEST_DIR")).join("expected");
    let isas = fs::read_dir(expected).unwrap();
    std::thread::scope(|scope| {
        for isa in isas {
            let isa = isa.unwrap().path().file_stem().unwrap().to_owned();
            let file = directory.join(&isa).with_extension("rules");
            scope.spawn(move || {
                let output = vb(&["check-rules", isa.to_str().unwrap(), file.to_str().unwrap()]);
                assert!(output.status.success(), "{output:?}");
            });
        }
    });
}
