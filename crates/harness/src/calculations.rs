//! Calculations about all rules together, which nobody can end from outside. Whoever needs one
//! waits for it only until a limit, and then it goes on beside everything else until the program
//! ends. Its result is thrown away.
use std::{
    fmt,
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread,
    time::Instant,
};

/// What a thread does.
pub type Job<'m> = Box<dyn FnOnce() + Send + 'm>;

/// One for the whole program, also if it opens an optimization again.
pub struct Calculations<'m> {
    /// Starts a thread, and never waits for it.
    spawn: Box<dyn Fn(Job<'m>) + Send + Sync + 'm>,
    /// What each one that was given up and still goes on is about.
    given_up: Arc<Mutex<Vec<String>>>,
}

/// Where a calculation is. Its thread and the one that waits only change this under its lock,
/// so the result counts or is given up, and never both.
enum Stage<T> {
    Running,
    /// The error is a panic.
    Done(thread::Result<T>),
    GivenUp,
    /// The result is with the one that waited.
    Taken,
}

impl Calculations<'static> {
    /// In threads that end with the program. **It must not end in the usual way while one still
    /// goes on,** because the solver is a library, which would be taken down below it.
    pub fn until_the_program_ends() -> Arc<Self> {
        Self::new(|job| drop(thread::spawn(job)))
    }
}

impl<'m> Calculations<'m> {
    pub fn new(spawn: impl Fn(Job<'m>) + Send + Sync + 'm) -> Arc<Self> {
        Arc::new(Self {
            spawn: Box::new(spawn),
            given_up: Arc::default(),
        })
    }

    /// How many still go on although nobody waits for them any more.
    pub fn given_up(&self) -> usize {
        locked(&self.given_up).len()
    }

    /// Whether one about the same was given up, and still goes on.
    pub(crate) fn is_given_up(&self, about: &str) -> bool {
        locked(&self.given_up).iter().any(|other| other == about)
    }

    /// The result, or `None` if there is none until then. If `work` panics in time, this does too.
    pub(crate) fn within<T: Send + 'm>(
        &self,
        until: Instant,
        about: &str,
        work: impl FnOnce() -> T + Send + 'm,
    ) -> Option<T> {
        let shared = Arc::new((Mutex::new(Stage::Running), Condvar::new()));
        let (given_up, own, name) = (
            Arc::clone(&self.given_up),
            Arc::clone(&shared),
            about.to_owned(),
        );
        (self.spawn)(Box::new(move || {
            let done = catch_unwind(AssertUnwindSafe(work));
            let (stage, bell) = &*own;
            let mut stage = locked(stage);
            match *stage {
                Stage::GivenUp => {
                    let mut all = locked(&given_up);
                    let index = all.iter().position(|other| *other == name);
                    all.swap_remove(index.expect("it was added when it was given up"));
                }
                _ => *stage = Stage::Done(done),
            }
            bell.notify_all();
        }));
        let (stage, bell) = &*shared;
        let left = until.saturating_duration_since(Instant::now());
        let waited =
            bell.wait_timeout_while(locked(stage), left, |stage| matches!(stage, Stage::Running));
        let (mut stage, _) = waited.unwrap_or_else(PoisonError::into_inner);
        match std::mem::replace(&mut *stage, Stage::Taken) {
            Stage::Done(done) => Some(done.unwrap_or_else(|panic| resume_unwind(panic))),
            _ => {
                *stage = Stage::GivenUp;
                locked(&self.given_up).push(about.into());
                None
            }
        }
    }
}

impl fmt::Debug for Calculations<'_> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "Calculations({} given up)", self.given_up())
    }
}

/// No change here can stop in the middle.
fn locked<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::{sync::mpsc, time::Duration};

    use super::*;

    fn soon() -> Instant {
        Instant::now() + Duration::from_millis(50)
    }

    fn later() -> Instant {
        Instant::now() + Duration::from_secs(1000)
    }

    fn wait_until(is_it: impl Fn() -> bool) {
        while !is_it() {
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn a_result_in_time_counts() {
        let all = Calculations::until_the_program_ends();
        assert_eq!(all.within(later(), "a", || 7), Some(7));
        assert_eq!(all.given_up(), 0);
    }

    #[test]
    fn a_late_result_is_thrown_away() {
        let all = Calculations::until_the_program_ends();
        let (go_on, waits) = mpsc::channel::<()>();
        let late = all.within(soon(), "a", move || {
            waits.recv().unwrap();
            7
        });
        assert_eq!(late, None);
        assert_eq!((all.given_up(), all.is_given_up("a")), (1, true));
        assert!(!all.is_given_up("b"));
        // Others do not wait for it.
        assert_eq!(all.within(later(), "a", || 8), Some(8));
        assert!(all.is_given_up("a"));
        go_on.send(()).unwrap();
        wait_until(|| all.given_up() == 0);
    }

    /// However close the end is to the limit, either the result counts or it is given up.
    #[test]
    fn a_result_at_the_limit_counts_or_is_given_up() {
        let all = Calculations::until_the_program_ends();
        for step in 0..200 {
            let wait = Duration::from_micros(10 * step);
            let until = Instant::now() + Duration::from_millis(1);
            if let Some(result) = all.within(until, "a", move || {
                thread::sleep(wait);
                step
            }) {
                assert_eq!(result, step);
            }
        }
        wait_until(|| all.given_up() == 0);
    }

    #[test]
    fn a_panic_reaches_whoever_waits() {
        let all = Calculations::until_the_program_ends();
        let work = || all.within(later(), "a", || panic!("a crash"));
        let error = catch_unwind(AssertUnwindSafe(work)).unwrap_err();
        assert_eq!(*error.downcast::<&str>().unwrap(), "a crash");
        // Nobody waits for this one any more.
        let late = all.within(Instant::now(), "a", || {
            thread::sleep(Duration::from_millis(20));
            panic!("a late crash")
        });
        assert_eq!(late, None::<()>);
        wait_until(|| all.given_up() == 0);
    }
}
