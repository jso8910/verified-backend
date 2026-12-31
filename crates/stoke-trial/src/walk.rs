//! The random walk. The idea and the kinds of changes are from STOKE (Schkufza, Sharma
//! and Aiken, ASPLOS 2013), and restarts, the start from a known sequence and the two
//! phases as in `stoke.rs` of TAILOR. docs/attribution.md has both.
//!
//! Nothing here is proved: [`Walk::check`] asks the prover about each program without an
//! error, and only its answer counts.
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use isa_spec::isa_specification::DecodeIndex;
use prover::{Answer, decide};
use rand::{Rng, RngExt, SeedableRng, rngs::StdRng};
use rules::{Rule, RuleSet, number::Constants};
use search::{
    code::{LANES, Lanes},
    pattern::{CONSTANTS, REGISTERS},
    trial::{Expected, Leaves, Outcome, SAMPLES, expected},
};

use crate::machine::{Field, Instruction, Machine, OPERANDS, Part, Program};

/// How many inputs the walk compares at first, in batches of [`LANES`].
const BATCHES: usize = 2;
/// With the examples against wrong programs.
const MOST_BATCHES: usize = 10;
/// Random batches that a program without an error must pass before the prover gets it.
const MORE: usize = 300;
/// How sure the walk is about each step. The first number of a chain chooses one.
const BETAS: [f64; 4] = [0.1, 0.03, 0.3, 0.01];
const CHAIN: u64 = 400_000;
/// What one cycle counts, in wrong bits, once something right is known.
const CYCLE: u32 = 4;

struct Batch {
    start: Vec<Lanes>,
    expected: Lanes,
    /// 0 for an input for which any result is right, but nothing undefined may happen.
    care: Lanes,
}

pub struct Settings {
    pub seed: u64,
    pub limit: Duration,
    /// How long it goes on after the first proof, for something cheaper.
    pub after: Duration,
    pub proof_limit: Duration,
    /// The numbers of instructions that the chains use in turn.
    pub slots: Vec<usize>,
}

#[derive(Clone, Default)]
pub struct Counts {
    pub steps: u64,
    pub chains: u64,
    pub questions: u64,
    pub unknown: u64,
    pub refused: u64,
    pub examples: u64,
}

pub struct Found {
    pub rule: Rule,
    pub program: Program,
    pub cycles: u32,
    pub after: Duration,
}

pub struct Walk<'w, 'm> {
    machine: Machine<'m>,
    original: &'w Rule,
    registers: Vec<String>,
    decoder: &'w DecodeIndex<'m>,
    batches: Vec<Batch>,
    seen: HashSet<Vec<Instruction>>,
    pub counts: Counts,
    pub found: Vec<Found>,
    pub undecided: Vec<String>,
}

struct Score {
    error: u32,
    result: usize,
    live: u64,
    cycles: u32,
}

/// Numbers that often matter: small ones, single bits, edges, and any others.
fn number(rng: &mut impl Rng) -> u32 {
    let any: u32 = rng.random();
    match rng.random_range(0..10) {
        0 => any & 31,
        1 => any & 63,
        2 => 1 << (any & 31),
        3 => (1u32 << (any & 31)).wrapping_sub(1),
        4 => (any & 15).wrapping_neg(),
        5 => (any >> 16 & 15).wrapping_add(0x7fff_fff8),
        6 => any >> (any & 31),
        7 => ((any | 1) as i32 as i64 as u32) << (any >> 8 & 31),
        _ => any,
    }
}

impl<'w, 'm> Walk<'w, 'm> {
    pub fn new(
        machine: Machine<'m>,
        original: &'w Rule,
        registers: Vec<String>,
        decoder: &'w DecodeIndex<'m>,
    ) -> Result<Self, String> {
        let mut walk = Self {
            machine,
            original,
            registers,
            decoder,
            batches: vec![],
            seen: HashSet::new(),
            counts: Counts::default(),
            found: vec![],
            undecided: vec![],
        };
        // The same for every seed of the walk.
        let mut rng = StdRng::seed_from_u64(1);
        for number in 0..BATCHES {
            let (batch, constants) = walk.batch(&mut rng, number == 0)?;
            walk.machine.add_batch(&constants)?;
            walk.batches.push(batch);
        }
        Ok(walk)
    }

    /// New inputs for which the pattern has a result.
    fn batch(
        &self,
        rng: &mut StdRng,
        with_samples: bool,
    ) -> Result<(Batch, Vec<Constants>), String> {
        let model = self.machine.model;
        let mut start = vec![[0; LANES]; self.machine.cells()];
        let (mut wanted, mut care, mut any_results) = ([0; LANES], [0; LANES], 0);
        let mut all = vec![];
        let mut tries = 0;
        while all.len() < LANES {
            tries += 1;
            if tries > 200_000 {
                return Err("too few inputs with a result".into());
            }
            let mut values: Vec<u32> = (0..REGISTERS.len()).map(|_| number(rng)).collect();
            if with_samples && tries <= SAMPLES.len() {
                values = SAMPLES[tries - 1].to_vec();
            }
            // Equal and nearly equal values are rare otherwise.
            if rng.random_range(0..6) == 0 {
                values[1] = values[0]
                    .wrapping_add(rng.random_range(0..3))
                    .wrapping_sub(1);
            }
            let numbers: Vec<u32> = CONSTANTS.iter().map(|_| number(rng)).collect();
            let signed = numbers.iter().map(|value| i64::from(*value as i32));
            let constants: Constants = CONSTANTS
                .map(str::to_owned)
                .into_iter()
                .zip(signed)
                .collect();
            if !self.original.applies(model, &constants)? {
                continue;
            }
            let leaves = Leaves {
                model,
                registers: &values,
                constants: &numbers,
                symbol: 0,
            };
            let lane = all.len();
            match expected(&self.original.pattern, leaves) {
                Expected::Outcome(Outcome::Value(value)) => {
                    wanted[lane] = value.into();
                    care[lane] = u32::MAX.into();
                }
                Expected::AnyResult if any_results < LANES / 4 => any_results += 1,
                _ => continue,
            }
            for cell in 0..self.machine.cells() {
                let implicit = cell.checked_sub(self.machine.named);
                start[cell][lane] = match implicit {
                    None => {
                        let name = self.registers.get(cell);
                        let index =
                            name.and_then(|name| REGISTERS.iter().position(|known| known == name));
                        // Nobody knows the others, so they are different each time.
                        index.map_or_else(|| rng.random::<u32>(), |index| values[index])
                    }
                    Some(index) => match self.machine.implicit.get(index) {
                        Some(register) => {
                            rng.random::<u32>()
                                & u32::MAX >> (32 - u32::from(register.width.min(32)))
                        }
                        None => self.machine.fixed[index - self.machine.implicit.len()].1,
                    },
                }
                .into();
            }
            all.push(constants);
        }
        Ok((
            Batch {
                start,
                expected: wanted,
                care,
            },
            all,
        ))
    }

    /// `None` if it is above the threshold, or no program of this ISA.
    fn score(&mut self, program: &Program, threshold: f64) -> Option<Score> {
        let named = self.machine.named;
        let mut errors = vec![0u32; named];
        let mut undefined = [0u32; 64];
        let mut cells = vec![];
        for (number, batch) in self.batches.iter().enumerate() {
            cells.clone_from(&batch.start);
            for (index, instruction) in program.iter().enumerate() {
                if let Some(instruction) = instruction {
                    undefined[index] += self.machine.run(instruction, number, &mut cells)?;
                }
            }
            for (error, cell) in errors.iter_mut().zip(&cells) {
                *error += cell
                    .iter()
                    .zip(batch.expected.iter().zip(&batch.care))
                    .map(|(a, (b, care))| ((a ^ b) & care).count_ones())
                    .sum::<u32>();
            }
            if f64::from(*errors.iter().min()?) > threshold {
                return None;
            }
        }
        let result = (0..named).min_by_key(|cell| errors[*cell])?;
        let (live, needed, cycles) = self.machine.live(program, result);
        let unknown = needed & !self.machine.known();
        let mut error = errors[result] + 32 * unknown.count_ones();
        for (index, count) in undefined.iter().enumerate().take(program.len()) {
            error += if live >> index & 1 == 1 { 8 * count } else { 0 };
        }
        Some(Score {
            error,
            result,
            live,
            cycles,
        })
    }

    fn register_field(&self, rng: &mut StdRng, reads: bool, writes: bool) -> Field {
        let machine = &self.machine;
        let read = match rng.random_range(0..10) {
            0 if reads && !machine.fixed.is_empty() => {
                let index = rng.random_range(0..machine.fixed.len());
                machine.named + machine.implicit.len() + index
            }
            _ if reads => rng.random_range(0..machine.named),
            _ => 0,
        };
        let write = if writes {
            rng.random_range(0..machine.named)
        } else {
            0
        };
        Field::Register {
            read: read as u8,
            write: write as u8,
        }
    }

    fn field(&self, rng: &mut StdRng, part: &Part, old: Option<Field>) -> Field {
        match part {
            Part::Register { reads, writes, .. } => {
                let new = self.register_field(rng, *reads, *writes);
                match (old, new) {
                    (
                        Some(Field::Register { read, write }),
                        Field::Register { read: r, write: w },
                    ) if *reads && *writes => match rng.random() {
                        true => Field::Register { read: r, write },
                        false => Field::Register { read, write: w },
                    },
                    _ => new,
                }
            }
            Part::Number {
                bits,
                raws,
                calculated,
                ..
            } => {
                let mask = (u64::MAX >> (64 - bits)) as u32;
                if let (Some(Field::Raw(raw)), true) = (old, rng.random_range(0..3) == 0) {
                    return Field::Raw(match rng.random_range(0..3) {
                        0 => raw.wrapping_add(1) & mask,
                        1 => raw.wrapping_sub(1) & mask,
                        _ => raw ^ 1 << rng.random_range(0..*bits),
                    });
                }
                if !calculated.is_empty() && rng.random() {
                    return Field::Calculated(rng.random_range(0..calculated.len()) as u16);
                }
                match raws.is_empty() {
                    true => Field::Raw(rng.random::<u32>() & mask),
                    false => Field::Raw(raws[rng.random_range(0..raws.len())]),
                }
            }
        }
    }

    fn instruction(&self, rng: &mut StdRng) -> Instruction {
        let index = rng.random_range(0..self.machine.forms.len());
        let mut fields = [Field::Nothing; OPERANDS];
        for (field, part) in fields.iter_mut().zip(&self.machine.forms[index].parts) {
            *field = self.field(rng, part, None);
        }
        Instruction {
            form: index as u16,
            fields,
        }
    }

    fn change(&self, rng: &mut StdRng, program: &mut Program) {
        let slot = rng.random_range(0..program.len());
        match (rng.random_range(0..8), program[slot]) {
            (0..=1, Some(mut instruction)) => {
                let alike = &self.machine.alike[usize::from(instruction.form)];
                let old = usize::from(instruction.form);
                instruction.form = alike[rng.random_range(0..alike.len())];
                // The numbers from constants belong to the form.
                let parts = &self.machine.forms[usize::from(instruction.form)].parts;
                for (index, part) in parts.iter().enumerate() {
                    if let (Field::Calculated(_), true) = (
                        instruction.fields[index],
                        old != usize::from(instruction.form),
                    ) {
                        instruction.fields[index] = self.field(rng, part, None);
                    }
                }
                program[slot] = Some(instruction);
            }
            (2..=4, Some(mut instruction)) => {
                let parts = &self.machine.forms[usize::from(instruction.form)].parts;
                if !parts.is_empty() {
                    let index = rng.random_range(0..parts.len());
                    instruction.fields[index] =
                        self.field(rng, &parts[index], Some(instruction.fields[index]));
                    program[slot] = Some(instruction);
                }
            }
            (5, _) => {
                let other = rng.random_range(0..program.len());
                program.swap(slot, other);
            }
            _ => program[slot] = (rng.random_range(0..4) != 0).then(|| self.instruction(rng)),
        }
    }

    /// The cycles and number of instructions that something new must be below.
    fn best(&self) -> Option<(u32, u32)> {
        self.found
            .last()
            .map(|found| (found.cycles, found.program.iter().flatten().count() as u32))
    }

    /// Asks the prover about a program without an error on all known inputs. An error
    /// means that the prover or the random tester has a mistake.
    fn check(
        &mut self,
        program: &Program,
        score: &Score,
        start: Instant,
        settings: &Settings,
        rng: &mut StdRng,
    ) -> Result<(), String> {
        let lives = program
            .iter()
            .enumerate()
            .filter(|(i, _)| score.live >> i & 1 == 1);
        let short: Program = lives.map(|(_, instruction)| *instruction).collect();
        let key: Vec<_> = short.iter().flatten().copied().collect();
        if !self.seen.insert(key) || short.is_empty() {
            return Ok(());
        }
        let known = self.batches.len();
        for _ in 0..MORE {
            let (batch, constants) = self.batch(rng, false)?;
            self.machine.add_batch(&constants)?;
            self.batches.push(batch);
            let right = std::mem::take(&mut self.batches);
            let last = right.last().expect("just added");
            let mut cells = last.start.clone();
            let ran = short.iter().flatten().try_for_each(|i| {
                (self.machine.run(i, known, &mut cells) == Some(0)).then_some(())
            });
            let mut results = cells[score.result]
                .iter()
                .zip(&last.expected)
                .zip(&last.care);
            let is_right = ran.is_some() && results.all(|((a, b), care)| (a ^ b) & care == 0);
            self.batches = right;
            if !is_right {
                self.counts.examples += 1;
                if known < MOST_BATCHES {
                    return Ok(());
                }
                self.batches.pop();
                self.machine.remove_batch();
                return Ok(());
            }
            self.batches.pop();
            self.machine.remove_batch();
        }
        let rule = self
            .machine
            .rule(&short, score.result, self.original, &self.registers);
        let model = self.machine.model;
        let text = rule.text(model);
        let rule = match RuleSet::parse(model, &text) {
            Ok(set) => set.rules[0].clone(),
            Err(error) => {
                self.counts.refused += 1;
                self.undecided.push(format!("refused, {error}: {text}"));
                return Ok(());
            }
        };
        self.counts.questions += 1;
        let decision = decide(model, &rule, None, settings.proof_limit)
            .map_err(|error| format!("{error}, for {text}"))?;
        match decision.answer {
            Answer::Proved => {
                if let Some(best) = self.found.last()
                    && rule.priority(model, self.decoder)?
                        >= best.rule.priority(model, self.decoder)?
                {
                    return Ok(());
                }
                self.found.push(Found {
                    rule,
                    program: short,
                    cycles: score.cycles,
                    after: start.elapsed(),
                });
            }
            Answer::Wrong(_) => self.counts.examples += 1,
            Answer::Unknown(open) => {
                self.counts.unknown += 1;
                self.undecided.push(format!("{}: {text}", open.reason));
            }
            Answer::Unsupported(reason) => {
                self.counts.refused += 1;
                self.undecided.push(format!("{reason}: {text}"));
            }
        }
        Ok(())
    }

    /// Walks until the time is over. `starts` are sequences to begin from. If the first is
    /// right, everything found is cheaper than it.
    pub fn run(
        &mut self,
        starts: &[Program],
        is_right: bool,
        settings: &Settings,
    ) -> Result<(), String> {
        let start = Instant::now();
        let mut rng = StdRng::seed_from_u64(settings.seed);
        let mut until = start + settings.limit;
        if is_right {
            let score = self
                .score(&starts[0], f64::INFINITY)
                .ok_or("the start does not run")?;
            if score.error != 0 {
                return Err(format!("the start has {} wrong bits", score.error));
            }
            self.check(&starts[0], &score, start, settings, &mut rng)?;
            if self.found.is_empty() {
                return Err("the start is not proved".into());
            }
        }
        for chain in 0.. {
            if Instant::now() >= until {
                break;
            }
            self.counts.chains += 1;
            let slots = settings.slots[chain % settings.slots.len()];
            let beta = BETAS[chain / settings.slots.len() % BETAS.len()];
            // Every other chain starts from what is known.
            let known = match (self.found.last(), chain % 2) {
                (Some(found), 0) => Some(found.program.clone()),
                (None, 0) if !starts.is_empty() => Some(starts[chain / 2 % starts.len()].clone()),
                _ => None,
            };
            let is_random = known.is_none();
            let mut current = known.unwrap_or_default();
            while current.len() < slots {
                let new = is_random && rng.random_range(0..4) != 0;
                current.push(new.then(|| self.instruction(&mut rng)));
            }
            let weight = |walk: &Self| {
                if walk.found.is_empty() || is_random {
                    0
                } else {
                    CYCLE
                }
            };
            let mut total = f64::INFINITY;
            let mut batches = self.batches.len();
            for step in 0..CHAIN {
                if step % 256 == 0 && Instant::now() >= until {
                    break;
                }
                self.counts.steps += 1;
                if batches != self.batches.len() {
                    // A new example can change the score of the current program.
                    batches = self.batches.len();
                    let score = self.score(&current, f64::INFINITY);
                    total = score.map_or(f64::INFINITY, |s| {
                        f64::from(s.error + weight(self) * s.cycles)
                    });
                }
                let mut next = current.clone();
                self.change(&mut rng, &mut next);
                let threshold = total - rng.random::<f64>().max(1e-300).ln() / beta;
                let Some(score) = self.score(&next, threshold) else {
                    continue;
                };
                let new = f64::from(score.error + weight(self) * score.cycles);
                if score.error == 0
                    && self
                        .best()
                        .is_none_or(|best| (score.cycles, score.live.count_ones()) < best)
                {
                    let known = self.found.len();
                    self.check(&next, &score, start, settings, &mut rng)?;
                    if known == 0 && self.found.len() == 1 {
                        until = until.min(Instant::now() + settings.after);
                        // From now on, chains start from it.
                        break;
                    }
                }
                if new <= threshold {
                    current = next;
                    total = new;
                }
            }
        }
        Ok(())
    }
}
