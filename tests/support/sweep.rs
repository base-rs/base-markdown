// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The size of the random sweeps. `cargo test` runs them small, so that the suite takes seconds,
//! and `cargo bake test:fuzz`, which sets `FULL_SWEEPS=1`, runs them at their full size, in a CI job
//! of its own that every pull request and the merge queue require (#201).

// A test that includes this uses what it needs of it.
#![allow(dead_code)]

extern crate std;

/// Whether the random sweeps run at their full size, as `FULL_SWEEPS=1` asks.
pub fn full() -> bool {
    match std::env::var("FULL_SWEEPS").as_deref() {
        Err(_) | Ok("0") => false,
        Ok("1") => true,
        Ok(other) => panic!(
            "FULL_SWEEPS={:?}: set it to 1 to run the sweeps at full size",
            other
        ),
    }
}

/// `small` inputs, or `full` where the sweeps run at their full size (`full()`).
pub fn size(small: usize, full: usize) -> usize {
    if self::full() {
        full
    } else {
        small
    }
}
