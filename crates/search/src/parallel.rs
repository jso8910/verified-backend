//! Work for several threads.
use std::{
    num::NonZero,
    sync::atomic::{AtomicUsize, Ordering},
    thread,
};

/// Calls `action` with each number below `count`, on all processors. Each thread has a
/// state of its own, and all states come back.
pub fn in_parallel<T: Send>(
    count: usize,
    state: impl Fn() -> T + Sync,
    action: impl Fn(&mut T, usize) + Sync,
) -> Vec<T> {
    let next = AtomicUsize::new(0);
    let threads = thread::available_parallelism().map_or(1, NonZero::get);
    thread::scope(|scope| {
        let run = || {
            let mut state = state();
            loop {
                let index = next.fetch_add(1, Ordering::Relaxed);
                if index >= count {
                    return state;
                }
                action(&mut state, index);
            }
        };
        let all: Vec<_> = (0..threads.min(count)).map(|_| scope.spawn(run)).collect();
        let all = all.into_iter().map(|thread| thread.join());
        all.map(|state| state.expect("no thread crashes")).collect()
    })
}

/// Asks about each item, several at the same time. The answers have the order of the items.
/// The error is the first one in this order, as if one was asked after the other. After an
/// error, no later item starts.
pub fn try_in_parallel<I: Sync, T: Send, E: Send>(
    items: &[I],
    ask: impl Fn(&I) -> Result<T, E> + Sync,
) -> Result<Vec<T>, E> {
    // Items before the first error go on, because one of them can have an earlier error.
    let first_error = AtomicUsize::new(usize::MAX);
    let answers = in_parallel(items.len(), Vec::new, |answers, index| {
        if index < first_error.load(Ordering::Relaxed) {
            let answer = ask(&items[index]);
            if answer.is_err() {
                first_error.fetch_min(index, Ordering::Relaxed);
            }
            answers.push((index, answer));
        }
    });
    let mut answers: Vec<_> = answers.into_iter().flatten().collect();
    answers.sort_by_key(|(index, _)| *index);
    answers.into_iter().map(|(_, answer)| answer).collect()
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, sync::Mutex, time::Duration};

    use super::*;

    #[test]
    fn answers_as_if_one_was_asked_after_the_other() {
        let items: Vec<u64> = (0..40).collect();
        // Earlier items need longer.
        let wait = |item: u64| thread::sleep(Duration::from_millis(40 - item));
        let double = |item: &u64| {
            wait(*item);
            Ok::<_, u64>(item * 2)
        };
        let expected: Vec<_> = items.iter().map(|item| item * 2).collect();
        assert_eq!(try_in_parallel(&items, double), Ok(expected));
        assert_eq!(try_in_parallel(&[], double), Ok(vec![]));

        let asked = Mutex::new(BTreeSet::new());
        let answer = try_in_parallel(&items, |item| {
            asked.lock().unwrap().insert(*item);
            wait(*item);
            match [5, 6, 7, 39].contains(item) {
                true => Err(*item),
                false => Ok(()),
            }
        });
        assert_eq!(answer, Err(5));
        assert!(asked.into_inner().unwrap().is_superset(&(0..=5).collect()));
    }

    #[test]
    fn nothing_new_starts_after_an_error() {
        let count = AtomicUsize::new(0);
        let answer = try_in_parallel(&[(); 10_000], |()| {
            count.fetch_add(1, Ordering::Relaxed);
            thread::sleep(Duration::from_millis(1));
            Err::<(), _>("error")
        });
        assert_eq!(answer, Err("error"));
        let threads = thread::available_parallelism().map_or(1, NonZero::get);
        assert!(count.into_inner() <= threads);
    }
}
