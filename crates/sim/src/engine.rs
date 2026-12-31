//! Runs single instructions, with the fast version where it can.
use isa_spec::evaluator::Runner;

use crate::{Program, Reason, fast::Fast, state::State};

pub struct Engine<'a> {
    program: &'a Program<'a>,
    /// The reference, which can run every instruction and makes all errors.
    runner: Runner<'a>,
    /// `None` to run everything with the reference.
    fast: Option<Fast<'a>>,
}

impl<'a> Engine<'a> {
    pub fn new(program: &'a Program<'a>) -> Self {
        Self {
            fast: Some(Fast::new(program)),
            ..Self::reference(program)
        }
    }

    /// Runs every instruction with isa-spec, as the fast version must do it.
    pub fn reference(program: &'a Program<'a>) -> Self {
        Self {
            program,
            runner: program.runner.clone(),
            fast: None,
        }
    }

    /// Before the first instruction of each new state.
    pub fn prepare(&self, state: &mut State) {
        if let Some(fast) = &self.fast {
            fast.prepare(state);
        }
    }

    /// Runs the instruction at the PC, and returns its cycles. After an error, the PC
    /// has any value.
    #[inline]
    pub fn step(&mut self, state: &mut State) -> Result<u32, Reason> {
        // A jump that isa-spec ran waits there for its delay slots.
        if let Some(fast) = &mut self.fast
            && !self.runner.in_delay_slot()
        {
            if let Some(cycles) = fast.step(state) {
                return Ok(cycles);
            }
            if fast.in_delay_slot() {
                // Waits for Q372: isa-spec's runner does not know the jump.
                let message = "waits for Q372: isa-spec cannot take over in a delay slot";
                return Err(Reason::Step(message.into()));
            }
        }
        let step = self.runner.step(state);
        let step = step.map_err(|error| self.program.reason(error))?;
        match step.undefined {
            // The hardware may do something else than the specification.
            Some(case) => Err(Reason::Undefined(case)),
            None => Ok(step.cycles),
        }
    }
}
