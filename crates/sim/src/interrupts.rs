//! Acts like interrupts of a real system, which use the stack of the program that
//! they stop. The program must work as if they did not exist.
use rand::{prelude::*, rngs::StdRng};

use crate::{Program, Reason, state::State};

/// How many bytes each interrupt overwrites.
const BYTES: u32 = 256;
/// How many instructions there are between two of them on average, if none changes
/// the stack pointer.
const DISTANCE: u32 = 100;

/// An interrupt comes after every instruction that changes the stack pointer, and
/// at random between others. The moments are the same ones in every run.
pub struct Interrupts {
    rng: StdRng,
    /// The stack pointer at the last one.
    last: u32,
    /// Instructions until the next random one.
    left: u32,
}

impl Interrupts {
    pub fn new(program: &Program, state: &State) -> Self {
        let mut interrupts = Self {
            rng: StdRng::seed_from_u64(1),
            last: state.get(program.abi.registers.stack_pointer),
            left: 0,
        };
        interrupts.wait();
        interrupts
    }

    /// TRIAL: [`Self::step`] for an instruction that did not change the stack pointer,
    /// if no random interrupt comes now.
    #[inline(always)]
    pub fn is_quiet(&mut self) -> bool {
        let is_quiet = self.left > 1;
        self.left -= u32::from(is_quiet);
        is_quiet
    }

    fn wait(&mut self) {
        self.left = self.rng.random_range(1..2 * DISTANCE);
    }

    /// Runs after each instruction. An interrupt overwrites what is below the stack
    /// pointer, except the area that the ABI protects.
    pub fn step(&mut self, program: &Program, state: &mut State) -> Result<(), Reason> {
        let sp = state.get(program.abi.registers.stack_pointer);
        self.left -= 1;
        if sp == self.last && self.left > 0 {
            return Ok(());
        }
        self.last = sp;
        self.wait();
        let (start, stack) = state.stack();
        let below = sp.checked_sub(start).map(|bytes| bytes as usize);
        let below = below.filter(|bytes| *bytes <= stack.len());
        let below = below.ok_or(Reason::OutsideStack(sp))?;
        // It only overwrites the stack, also if there is little space left.
        let end = below.saturating_sub(program.abi.call.red_zone as usize);
        let start = end.saturating_sub(BYTES as usize);
        self.rng.fill(&mut stack[start..end]);
        Ok(())
    }
}
