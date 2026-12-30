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
