//! Which entries of the work list go to one agent together, the same for all ISAs.
//! "Details of the selection harness" in docs/decisions.md has the table.
use rules::{
    operation::{Binary, Operation},
    work_list::{Entry, Section},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    ConstantsAndAddresses,
    LoadsAndStores,
    ComparisonsAndBranches,
    FramesAndCopies,
    Arithmetic,
    Rest,
}

impl Group {
    /// For a report.
    pub fn name(self) -> &'static str {
        match self {
            Self::ConstantsAndAddresses => "constants and addresses",
            Self::LoadsAndStores => "loads and stores",
            Self::ComparisonsAndBranches => "comparisons and branches",
            Self::FramesAndCopies => "stack frames and copies",
            Self::Arithmetic => "arithmetic",
            Self::Rest => "the rest",
        }
    }

    pub fn of(entry: &Entry) -> Self {
        use Binary::*;
        match entry.operation() {
            Operation::Value => Self::ConstantsAndAddresses,
            Operation::Load { .. } | Operation::Store(_) => Self::LoadsAndStores,
            Operation::Branch | Operation::Select | Operation::Compare(_) => {
                Self::ComparisonsAndBranches
            }
            Operation::Copy => Self::FramesAndCopies,
            // Additions to the stack pointer and the frame pointer.
            _ if entry.section == Section::Frame => Self::FramesAndCopies,
            Operation::SignExtend(_)
            | Operation::Binary(
                Add | Sub | And | Or | Xor | ShiftLeft | ShiftRightLogical | ShiftRightArithmetic
                | Mul | MulHighUnsigned | MulHighSigned | DivUnsigned | DivSigned | RemUnsigned
                | RemSigned,
            ) => Self::Arithmetic,
            _ => Self::Rest,
        }
    }
}

/// Divides entries among agents, with at most `most` for each one. Required entries come
/// first.
pub fn groups<'a>(entries: impl IntoIterator<Item = &'a Entry>, most: usize) -> Vec<Vec<String>> {
    let mut entries: Vec<_> = entries.into_iter().collect();
    entries.sort_by_key(|entry| (Group::of(entry), !entry.is_required));
    let groups = entries.chunk_by(|a, b| Group::of(a) == Group::of(b));
    let mut parts: Vec<_> = groups.flat_map(|group| group.chunks(most.max(1))).collect();
    parts.sort_by_key(|part| !part[0].is_required);
    let names = |part: &[&Entry]| part.iter().map(|entry| entry.name.clone()).collect();
    parts.into_iter().map(names).collect()
}
