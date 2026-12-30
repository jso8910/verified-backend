//! Small invented ISAs for testing backend generators, a deterministic random
//! encoding generator, and ISAs that the generator must refuse.
pub mod asm;
mod common;
mod fixed32;
pub mod random;
pub mod rejected;
pub mod toyflags;
pub mod toymin;
pub mod toymixed;
pub mod toyshort;
pub mod toytiny;

use isa_abi::Abi;
use isa_spec::machine::Machine;

/// The four valid toy ISAs with their ABIs.
pub fn all() -> Vec<(Machine, Abi)> {
    vec![
        (toymin::machine(), toymin::abi()),
        (toyflags::machine(), toyflags::abi()),
        (toyshort::machine(), toyshort::abi()),
        (toymixed::machine(), toymixed::abi()),
    ]
}
