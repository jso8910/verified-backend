//! What a mark says about an instruction.
use std::{collections::BTreeSet, fmt, str::FromStr};

/// What the names of marks start with. The simulator does not show symbols with a `$`.
pub(super) const PREFIX: &str = "$rule:";

/// What an instruction is for, if the program did not ask for it. An instruction can have
/// several: the copy for a tied operand is also a copy.
///
/// The compiler writes each fact on its own, and does not say what belongs together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Purpose {
    /// Copies a register.
    Copy,
    /// Copies an operand that the next instruction overwrites. Only after register allocation: a
    /// copy that LLVM makes for this before is like its others.
    TiedCopy,
    /// Saves or restores a value for which no register was left.
    Spill,
    /// Saves or restores a register of the caller, at the start or end of a function.
    SavedRegister,
    /// Moves the stack or frame pointer. A stack variable of variable size moves it with a
    /// copy, which has only `Copy`.
    StackPointer,
    /// Gets the address of a jump that is too far for one instruction.
    LongJump,
}

impl Purpose {
    /// As `purposeName` in crates/emit/templates/Marks.cpp.
    const NAMES: [(&str, Self); 6] = [
        ("copy", Self::Copy),
        ("tied_copy", Self::TiedCopy),
        ("spill", Self::Spill),
        ("saved_register", Self::SavedRegister),
        ("stack_pointer", Self::StackPointer),
        ("long_jump", Self::LongJump),
    ];
}

/// The mark of an instruction. As text, it is the name of the rule, then each purpose after a
/// `:`, and each rewrite after a `$`, in any order: `add_imm:copy$mul_by_5`. Names of rules
/// have neither character, but they can have a `.` (`tokens` in crates/rules/src/parse.rs).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Mark {
    /// The rule that wrote the instruction.
    pub rule: String,
    pub purposes: BTreeSet<Purpose>,
    /// The rewrites that it came from. One that applied several times is here once.
    pub rewrites: BTreeSet<String>,
}

impl FromStr for Mark {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let next = |text: &str| text.find([':', '$']).unwrap_or(text.len());
        let (rule, mut rest) = text.split_at(next(text));
        let mut mark = Self {
            rule: rule.to_owned(),
            purposes: BTreeSet::new(),
            rewrites: BTreeSet::new(),
        };
        let mut has_empty = rule.is_empty();
        while let Some(kind) = rest.chars().next() {
            let (name, others) = rest[1..].split_at(next(&rest[1..]));
            rest = others;
            has_empty |= name.is_empty();
            if kind == '$' {
                mark.rewrites.insert(name.to_owned());
                continue;
            }
            let known = Purpose::NAMES.iter().find(|(known, _)| *known == name);
            let known = known.ok_or_else(|| format!("the mark {text} has an unknown part"))?;
            mark.purposes.insert(known.1);
        }
        if has_empty {
            return Err(format!("the mark {text:?} has an empty name"));
        }
        Ok(mark)
    }
}

impl fmt::Display for Mark {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.rule)?;
        for (name, purpose) in Purpose::NAMES {
            if self.purposes.contains(&purpose) {
                write!(f, ":{name}")?;
            }
        }
        self.rewrites
            .iter()
            .try_for_each(|name| write!(f, "${name}"))
    }
}
