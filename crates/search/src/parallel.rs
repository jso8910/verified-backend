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
    in_parallel_at_most(NonZero::<usize>::MAX, count, state, action)
}

/// The same with at most this many threads, also if there are more processors.
fn in_parallel_at_most<T: Send>(
    most: NonZero<usize>,
    count: usize,
    state: impl Fn() -> T + Sync,
    action: impl Fn(&mut T, usize) + Sync,
) -> Vec<T> {
    let next = AtomicUsize::new(0);
    let processors = thread::available_parallelism().unwrap_or(NonZero::<usize>::MIN);
    let threads = processors.min(most).get();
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

/// Asks about each item, at most `most` at the same time, and never more than there are
/// processors. The answers have the order of the items.
///
/// Errors for which `is_serious` is true come before all others, and after one, no later
/// item starts. After another error, all items are still asked, so that it cannot hide a
/// serious one. Of equal errors, the first one in the order of the items counts.
pub fn try_in_parallel<I: Sync, T: Send, E: Send>(
    most: NonZero<usize>,
    items: &[I],
    ask: impl Fn(&I) -> Result<T, E> + Sync,
    is_serious: impl Fn(&E) -> bool + Sync,
) -> Result<Vec<T>, E> {
    // Items before the first serious error go on, because one of them can have another one.
    let first_serious = AtomicUsize::new(usize::MAX);
    let answers = in_parallel_at_most(most, items.len(), Vec::new, |answers, index| {
        if index < first_serious.load(Ordering::Relaxed) {
            let answer = ask(&items[index]);
            if answer.as_ref().is_err_and(&is_serious) {
                first_serious.fetch_min(index, Ordering::Relaxed);
            }
            answers.push((index, answer));
        }
    });
    let mut answers: Vec<_> = answers.into_iter().flatten().collect();
    answers.sort_by_key(|(index, _)| *index);
    let serious = answers
        .iter()
        .position(|(_, answer)| answer.as_ref().is_err_and(&is_serious));
    if let Some(index) = serious {
        // It becomes the only answer, and `collect` returns it.
        answers = vec![answers.swap_remove(index)];
    }
    answers.into_iter().map(|(_, answer)| answer).collect()
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, sync::Mutex, time::Duration};

    use super::*;

    const ALL: NonZero<usize> = NonZero::<usize>::MAX;

    #[test]
    fn asks_about_no_more_than_allowed_at_once() {
        let processors = thread::available_parallelism().map_or(1, NonZero::get);
        for most in [1, 2, 3, usize::MAX] {
            let (now, highest) = (AtomicUsize::new(0), AtomicUsize::new(0));
            let ask = |item: &usize| {
                let count = now.fetch_add(1, Ordering::SeqCst) + 1;
                highest.fetch_max(count, Ordering::SeqCst);
                thread::sleep(Duration::from_millis(5));
                now.fetch_sub(1, Ordering::SeqCst);
                Ok::<_, String>(*item)
            };
            let items: Vec<_> = (0..40).collect();
            let answers = try_in_parallel(NonZero::new(most).unwrap(), &items, ask, |_| true);
            assert_eq!(answers, Ok(items));
            let highest = highest.into_inner();
            assert!(highest <= most.min(processors), "{highest} with {most}");
        }
    }

    #[test]
    fn answers_have_the_order_of_the_items() {
        let items: Vec<u64> = (0..40).collect();
        // Earlier items need longer.
        let wait = |item: u64| thread::sleep(Duration::from_millis(40 - item));
        let double = |item: &u64| {
            wait(*item);
            Ok::<_, u64>(item * 2)
        };
        let expected: Vec<_> = items.iter().map(|item| item * 2).collect();
        assert_eq!(try_in_parallel(ALL, &items, double, |_| true), Ok(expected));
        assert_eq!(try_in_parallel(ALL, &[], double, |_| true), Ok(vec![]));

        // These items have errors, and those from `serious` on are serious.
        let first = |serious: u64| {
            let asked = Mutex::new(BTreeSet::new());
            let ask = |item: &u64| {
                asked.lock().unwrap().insert(*item);
                wait(*item);
                match [5, 6, 7, 39].contains(item) {
                    true => Err(*item),
                    false => Ok(()),
                }
            };
            let answer = try_in_parallel(ALL, &items, ask, |item| *item >= serious);
            (answer.unwrap_err(), asked.into_inner().unwrap())
        };
        for (serious, expected) in [(0, 5), (6, 6), (8, 39), (40, 5)] {
            let (error, asked) = first(serious);
            assert_eq!(error, expected);
            // Another error must not hide a serious one.
            let needed = if serious < 8 { error } else { 39 };
            assert!(asked.is_superset(&(0..=needed).collect()), "{asked:?}");
        }
    }

    #[test]
    fn nothing_new_starts_after_a_serious_error() {
        let count = AtomicUsize::new(0);
        let ask = |(): &()| {
            count.fetch_add(1, Ordering::Relaxed);
            thread::sleep(Duration::from_millis(1));
            Err::<(), _>("error")
        };
        let answer = try_in_parallel(ALL, &[(); 10_000], ask, |_| true);
        assert_eq!(answer, Err("error"));
        let threads = thread::available_parallelism().map_or(1, NonZero::get);
        assert!(count.into_inner() <= threads);
    }
}
