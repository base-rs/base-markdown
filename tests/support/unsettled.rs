// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Ending an editing session without its commit, which gives its tree as it is, not normalized.
//! The library's public API has no such call, so only the crate's own tests, which give their own
//! form of this module (`src/lib.rs`), write a tree that is not normalized (`src/markdown/tests.rs`).

use base_markdown::{Document, Editor};

/// `editor`'s tree as it is, which only the crate's own tests can give.
///
/// # Panics
/// Always: what calls it is a test of writing a tree that is not normalized, which belongs among
/// the crate's own tests.
pub fn end<S: AsRef<str>>(_editor: Editor<'_, S>) -> Document<S> {
    panic!("only the crate's own tests write a tree that is not normalized (src/markdown/tests.rs)")
}
