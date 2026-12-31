//! Says what the search does while it runs, so that a long one can be understood
//! before it ends.
use std::{
    collections::{BTreeMap, HashMap},
    fmt::Display,
    sync::Mutex,
    time::{Duration, Instant},
};

use model::TargetModel;

use crate::{
    judge::Judged,
    pattern::{Pattern, Shape, by_shape},
};

/// Where the lines go. Each begins with the seconds since this was made.
pub struct Progress<'w> {
    start: Instant,
    write: Option<&'w (dyn Fn(&str) + Sync)>,
}

impl<'w> Progress<'w> {
    pub fn new(write: &'w (dyn Fn(&str) + Sync)) -> Self {
        Self {
            start: Instant::now(),
            write: Some(write),
        }
    }

    /// Says nothing.
    pub fn quiet() -> Self {
        Self {
            start: Instant::now(),
            write: None,
        }
    }

    pub fn say(&self, line: impl Display) {
        if let Some(write) = self.write {
            write(&format!(
                "[{:8.1} s] {line}",
                self.start.elapsed().as_secs_f64()
            ));
        }
    }
}

/// What looking for the pairs of one shape took.
#[derive(Clone, Copy, Debug, Default)]
pub struct Looked {
    pub time: Duration,
    /// Whether the time was over before the end.
    pub is_over: bool,
}

/// Counts the decisions for each shape. Patterns of different shapes are decided at the
/// same time, so a shape ends with its last pattern.
pub(crate) struct Decisions<'a> {
    progress: &'a Progress<'a>,
    /// How many instructions the candidates have.
    instructions: usize,
    model: &'a TargetModel<'a>,
    patterns: &'a [Pattern],
    looked: &'a HashMap<Shape, Looked>,
    open: Mutex<HashMap<Shape, Open>>,
}

#[derive(Default)]
struct Open {
    patterns: usize,
    left: usize,
    candidates: usize,
    questions: usize,
    undecided: usize,
    /// Those with undecided candidates, by their numbers, with how many.
    undecided_patterns: BTreeMap<usize, usize>,
    time: Duration,
}

impl<'a> Decisions<'a> {
    pub fn new(
        progress: &'a Progress<'a>,
        instructions: usize,
        model: &'a TargetModel<'a>,
        patterns: &'a [Pattern],
        looked: &'a HashMap<Shape, Looked>,
    ) -> Self {
        let open = by_shape(patterns).into_iter().map(|(shape, same)| {
            let open = Open {
                patterns: same.len(),
                left: same.len(),
                ..Open::default()
            };
            (shape, open)
        });
        Self {
            progress,
            instructions,
            model,
            patterns,
            looked,
            open: Mutex::new(open.collect()),
        }
    }

    /// Everything about one pattern is decided.
    pub fn end(&self, pattern: usize, candidates: usize, judged: &Judged) {
        let shape = self.patterns[pattern].shape;
        let mut open = self.open.lock().expect("no other thread has crashed");
        let open = open.get_mut(&shape).expect("every shape is there");
        open.left -= 1;
        open.candidates += candidates;
        open.questions += judged.questions;
        open.undecided += judged.undecided.len();
        if !judged.undecided.is_empty() {
            open.undecided_patterns
                .insert(pattern, judged.undecided.len());
        }
        open.time += judged.time;
        if open.left > 0 {
            return;
        }
        let looked = self.looked.get(&shape).copied().unwrap_or_default();
        let pairs = match self.instructions {
            1 => String::new(),
            _ => format!(" {:.1} s for pairs,", looked.time.as_secs_f64()),
        };
        self.progress.say(format_args!(
            "{shape}, {} instruction(s): ends. {} patterns, {} candidates,{pairs} {:.1} s for \
             decisions, {} questions, {} undecided{}",
            self.instructions,
            open.patterns,
            open.candidates,
            open.time.as_secs_f64(),
            open.questions,
            open.undecided,
            if looked.is_over {
                ", STOPPED by the time limit for pairs"
            } else {
                ""
            },
        ));
        // Here and not only at the end, so that they are known if the search is stopped.
        for (pattern, count) in &open.undecided_patterns {
            let pattern = self.patterns[*pattern].node.text(self.model);
            self.progress.say(format_args!(
                "{shape}, {} instruction(s): {count} undecided for {pattern}",
                self.instructions
            ));
        }
    }
}
