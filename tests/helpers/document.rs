// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The helpers that `tests/document.rs` and the crate's tests taken from it,
//! `src/tests/document.rs`, share, which each includes, so that each is written once.

#![allow(dead_code)]

use base_markdown::{Document, ParseOptions};

pub(crate) fn empty() -> Document {
    Document::parse(String::new(), &ParseOptions::default()).unwrap()
}
