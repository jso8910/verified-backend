//! A saved result of the search, so that a run needs no real one. That would take long.
use std::{fs, path::Path};

use model::TargetModel;
use rules::RuleSet;
use search::{Compared, Found, pattern::patterns};

use super::common::LIMIT;

/// The name of the run.
pub const RUN: &str = "run";

/// Right for toymin, each for another entry, in the order of the search.
#[allow(dead_code)]
pub const RULES: &str = "\
select add
  (add $a $b)
  ADD rd=$dst ra=$a rb=$b

select sub
  (sub $a $b)
  SUB rd=$dst ra=$a rb=$b

select and
  (and $a $b)
  AND rd=$dst ra=$a rb=$b

select xor
  (xor $a $b)
  XOR rd=$dst ra=$a rb=$b
";

/// Right for toymin, but only for one number. So it covers no entry.
/// Only some tests with this file use it.
#[allow(dead_code)]
pub const EIGHT_TIMES: &str = "\
select mul_slli
  (mul $a #c)
  if c == 8
  SLLI rd=$dst ra=$a shamt=3
";

/// Right for toymin, with several operations.
#[allow(dead_code)]
pub const LBU: &str = "select lbu\n  (load8u (add $a #c))\n  LBU rd=$dst imm=c ra=$a\n";

/// For [`Found::larger`].
#[allow(dead_code)]
pub fn larger(pattern: &str, rule: &str) -> Compared {
    Compared {
        pattern: pattern.into(),
        proved: vec![rule.into()],
        undecided: vec![],
    }
}

/// A result with these rules, as if everything else had been compared. Rules for larger
/// patterns are left out.
pub fn found(model: &TargetModel, rules: &str) -> Found {
    let rules = RuleSet::split(model, rules).unwrap();
    let compared = patterns().into_iter().map(|pattern| {
        let own = rules
            .iter()
            .filter(|(_, rule)| rule.pattern == pattern.node);
        Compared {
            pattern: pattern.node.text(model),
            proved: own.map(|(text, _)| format!("{text}\n")).collect(),
            undecided: vec![],
        }
    });
    Found::complete(model, LIMIT, compared.collect())
}

/// Saves it for the run in this folder of runs.
pub fn save(folder: &Path, found: &Found) {
    fs::create_dir_all(folder.join(RUN)).unwrap();
    fs::write(folder.join(RUN).join("search.json"), found.save()).unwrap();
}
