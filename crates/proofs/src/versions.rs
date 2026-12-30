//! What all proofs of a file depend on.
use std::fmt::Debug;

use model::TargetModel;
use source_hash::Hash;

/// The first line of a file with proofs. `docs/prover.md` lists what each part covers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Versions {
    /// The source code of the prover and all that it uses.
    pub prover: String,
    /// The crate of the ISA, and the machine that the proofs are about.
    pub isa: String,
    /// The ABI that the proofs are about. Its source code is part of `isa`.
    pub abi: String,
    /// The version of Z3 that runs now.
    pub z3: String,
}

impl Versions {
    /// Of this program and a target. `name` is the crate that describes its ISA.
    pub fn new(model: &TargetModel, name: &str) -> Result<Self, String> {
        // Each crate, followed by its hash.
        let mut isas = env!("VB_ISAS").split(' ');
        isas.find(|isa| *isa == name)
            .ok_or_else(|| format!("no crate of an ISA is named {name}"))?;
        let source = isas.next().ok_or("the last crate has no hash")?;
        let z3 = prover::solver_version().split_whitespace();
        Ok(Self {
            prover: prover_hash(cfg!(debug_assertions)),
            isa: hash_of(&[source, &text_of(model.machine)]),
            abi: hash_of(&[&text_of(model.abi)]),
            // The file has one word for it.
            z3: z3.collect::<Vec<_>>().join("-"),
        })
    }

    /// What has changed from this version to another one, if anything has.
    pub fn difference(&self, now: &Self) -> Option<String> {
        let changed = [
            (self.prover != now.prover).then_some("the source code of the prover"),
            (self.isa != now.isa).then_some("the ISA specification"),
            (self.abi != now.abi).then_some("the ABI"),
            (self.z3 != now.z3).then_some("the version of Z3"),
        ];
        let changed: Vec<_> = changed.into_iter().flatten().collect();
        let verb = if changed.len() == 1 { "has" } else { "have" };
        (!changed.is_empty()).then(|| format!("{} {verb} changed", changed.join(" and ")))
    }
}

/// Of the source code, and whether the tool runs with debug assertions. Without them,
/// overflow in the tool itself could go unnoticed.
fn prover_hash(has_debug_assertions: bool) -> String {
    let checks = match has_debug_assertions {
        true => "with debug assertions",
        false => "without debug assertions",
    };
    hash_of(&[env!("VB_PROVER"), checks])
}

/// Everything in a value, because its type derives `Debug`.
fn text_of(value: &impl Debug) -> String {
    format!("{value:?}")
}

fn hash_of(parts: &[&str]) -> String {
    let mut hash = Hash::default();
    for part in parts {
        hash.add(part.as_bytes());
    }
    hash.text()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Also in what `vb` uses, and not only in the build script.
    #[test]
    fn the_source_code_counts() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let versions = Versions::new(&model, "toy-isas").unwrap();
        assert_eq!(versions.prover, prover_hash(cfg!(debug_assertions)));
        let hash = hash_of(&[env!("VB_PROVER"), "with debug assertions"]);
        assert_eq!(prover_hash(true), hash);
        assert_ne!(prover_hash(false), hash);
        assert_ne!(versions.prover, hash_of(&["", "with debug assertions"]));
        // All of it, in one word.
        let z3: Vec<_> = versions.z3.split('-').collect();
        let now: Vec<_> = prover::solver_version().split([' ', '-']).collect();
        assert_eq!(z3, now);
        assert!(!versions.z3.is_empty());
    }

    /// `docs/prover.md` says why each of them counts, or does not.
    #[test]
    fn the_right_crates_count() {
        let crates: Vec<_> = env!("VB_PROVER_CRATES").split(' ').collect();
        for name in [
            "proofs", "prover", "rules", "model", "isa-spec", "isa-abi", "z3", "z3-sys", "rand",
            "rhai",
        ] {
            assert!(crates.contains(&name), "{name}");
        }
        let isas = ["isa-arm", "isa-lanai", "isa-or1k", "isa-riscv", "toy-isas"];
        for name in isas.iter().chain(&["emit", "cli", "search", "sim"]) {
            assert!(!crates.contains(name), "{name}");
        }
        let known: Vec<_> = env!("VB_ISAS").split(' ').step_by(2).collect();
        assert!(isas.iter().all(|name| known.contains(name)), "{known:?}");
    }
}
