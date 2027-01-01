// Released under the MIT License.
// Copyright, 2026-2027, by Samuel Williams.

#![allow(dead_code)]

// The crate's own tests share these files, through a module of their own that gives its own
// `unsettled` (`src/lib.rs`), so a file added here is added there too.
pub mod corpus;
pub mod fixture;
pub mod linear;
mod normalize;
pub mod parallel;
pub mod round_trip;
pub mod session;
pub mod unsettled;

// Each test file uses its own of these.
#[allow(unused_imports)]
pub use normalize::{
    joined_by_normalize, normalized, unchanged_by_normalize, view_unchanged_by_normalize,
};
