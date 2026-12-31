//! One run of a program or a function, and the comparison of both versions.
use std::{collections::HashMap, time::Instant};

use crate::{
    Exit, Failure, Options, Program, Reason, engine::Engine, interrupts::Interrupts, state::State,
};

/// How many instructions run between two looks at the clock.
const STEPS_PER_CHECK: u64 = 100_000;

pub struct Run<'p, 'e> {
    program: &'p Program<'p>,
    engine: &'e mut Engine<'p>,
    pub state: State<'p>,
    /// The run ends before the instruction at this address.
    stop: Option<u32>,
    options: Options,
    start: Instant,
    interrupts: Option<Interrupts>,
    last_sp: u32,
    pub steps: u64,
}

/// The status if the program exits, and `None` at [`Run::stop`].
type End = Result<Option<u32>, Reason>;

impl<'p, 'e> Run<'p, 'e> {
    pub fn new(
        program: &'p Program<'p>,
        engine: &'e mut Engine<'p>,
        mut state: State<'p>,
        stop: Option<u32>,
        options: Options,
    ) -> Self {
        engine.prepare(&mut state);
        state.executed = options.records_executed.then(HashMap::new);
        let interrupts = options.has_interrupts;
        Self {
            interrupts: interrupts.then(|| Interrupts::new(program, &state)),
            last_sp: state.get(program.abi.registers.stack_pointer),
            start: Instant::now(),
            steps: 0,
            program,
            engine,
            state,
            stop,
            options,
        }
    }

    pub fn finish(&mut self) -> Result<Option<u32>, Failure> {
        loop {
            if let Some(end) = self.step() {
                return end.map_err(|reason| self.failure(reason));
            }
        }
    }

    pub fn failure(&self, reason: Reason) -> Failure {
        self.program.failure(reason, &self.state, self.steps)
    }

    /// Runs one instruction, unless the run ends before it. After an error, the PC is
    /// that of the instruction.
    #[inline(always)]
    fn step(&mut self) -> Option<End> {
        let Self { program, state, .. } = self;
        let registers = &program.abi.registers;
        let pc = state.get(program.machine.isa.pc);
        if let Some(status) = state.exit_status() {
            return Some(Ok(Some(status)));
        }
        if self.stop == Some(pc) {
            return Some(Ok(None));
        }
        if self.steps == self.options.max_steps {
            return Some(Err(Reason::StepLimit));
        }
        // Asking for the time at every step would be slow.
        if self.steps.is_multiple_of(STEPS_PER_CHECK)
            && self.start.elapsed() >= self.options.max_time
        {
            return Some(Err(Reason::TimeLimit));
        }
        state.step = self.steps;
        let reason = match self.engine.step(state) {
            Ok(cycles) => {
                let cycles = u64::from(cycles);
                if let Some(executed) = &mut state.executed {
                    *executed.entry(pc).or_default() += cycles;
                }
                state.cycles += cycles;
                None
            }
            Err(reason) => Some(reason),
        };
        let sp = state.get(registers.stack_pointer);
        // An unchanged stack pointer was checked before, except at the first step.
        let is_checked = sp == self.last_sp && self.steps > 0;
        let unaligned = || program.unaligned_stack(self.last_sp, sp);
        let reason = reason.or_else(|| (!is_checked).then(unaligned).flatten());
        self.last_sp = sp;
        let interrupted = || self.interrupts.as_mut()?.step(program, state).err();
        if let Some(reason) = reason.or_else(interrupted) {
            state.set(program.machine.isa.pc, pc);
            return Some(Err(reason));
        }
        self.steps += 1;
        None
    }
}

impl Program<'_> {
    /// Like [`Self::run_with`], but runs both versions of the simulator, and compares
    /// everything that a program can change after every instruction. If they differ,
    /// the reason is [`Reason::Versions`]. It takes a little longer than the slow
    /// version, which gives the result.
    pub fn run_both(&self, options: Options) -> Result<Exit, Failure> {
        let mut engines = [Engine::reference(self), Engine::new(self)];
        let mut runs = engines.each_mut().map(|engine| {
            let mut state = self.first_state();
            state.accesses = Some(Default::default());
            Run::new(self, engine, state, None, options)
        });
        let [slow, fast] = &mut runs;
        // The clock does not show the same time to both.
        fast.options.max_time = std::time::Duration::MAX;
        let mut registers = vec![];
        loop {
            registers.clone_from(&slow.state.values);
            let pc = slow.state.get(self.machine.isa.pc);
            let end = slow.step();
            if end == Some(Err(Reason::TimeLimit)) {
                return Err(slow.failure(Reason::TimeLimit));
            }
            let fast_end = fast.step();
            let difference = match end == fast_end {
                true => slow.state.difference(&fast.state, end.is_some()),
                false => Some(format!("{end:?} and {fast_end:?}")),
            };
            if let Some(difference) = difference {
                let roles = self.abi.registers.roles.iter().map(|role| {
                    let index = usize::from(role.register.identifier);
                    format!("{} = {:#x}", role.name, registers[index])
                });
                let roles: Vec<_> = roles.collect();
                let before = roles.join(", ");
                slow.state.set(self.machine.isa.pc, pc);
                let text = format!("{difference}, with these registers before: {before}");
                return Err(slow.failure(Reason::Versions(text)));
            }
            if let Some(end) = end {
                let status = end.map_err(|reason| slow.failure(reason))?;
                let [slow, _] = runs;
                return Ok(slow.state.into_exit(status, slow.steps));
            }
        }
    }
}
