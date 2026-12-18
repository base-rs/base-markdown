// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Run the cases of a sweep on a few threads. `cargo test` already runs tests in parallel, so a
//! sweep takes at most `THREADS` threads of its own, and fewer where the machine has fewer, so that
//! a loaded machine is not given more threads than it can run.

// The library, which is `no_std`, includes this file for its own tests too.
extern crate std;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::vec::Vec;

/// The most threads one sweep runs on.
const THREADS: usize = 4;

/// The most cases a thread takes at a time, so that threads do not contend for each case of a
/// large sweep. A small sweep's threads take one at a time, so that they share it evenly.
const CHUNK: usize = 8;

/// The threads a sweep runs on: `THREADS`, or the machine's parallelism where that is less.
pub fn threads() -> usize {
    std::thread::available_parallelism().map_or(1, |count| count.get().min(THREADS))
}

/// `work` applied to each index of `0..count`, on up to `threads()` threads, in index order. A
/// panic in `work` panics the sweep, after the thread that panicked prints its message.
pub fn map<T: Send>(count: usize, work: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let threads = threads();
    let chunk = (count / (threads * CHUNK)).clamp(1, CHUNK);
    let next = AtomicUsize::new(0);
    let results = Mutex::new(Vec::with_capacity(count));
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                let mut done = Vec::new();
                loop {
                    let start = next.fetch_add(chunk, Ordering::Relaxed);
                    if start >= count {
                        break;
                    }
                    for index in start..(start + chunk).min(count) {
                        done.push((index, work(index)));
                    }
                }
                results.lock().unwrap().append(&mut done);
            });
        }
    });
    let mut results = results.into_inner().unwrap();
    results.sort_unstable_by_key(|&(index, _)| index);
    results.into_iter().map(|(_, result)| result).collect()
}

/// `check` applied to each of `items` on up to `threads()` threads (`map`).
pub fn each<T: Sync>(items: &[T], check: impl Fn(&T) + Sync) {
    map(items.len(), |index| check(&items[index]));
}
