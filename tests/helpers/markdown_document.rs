// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The helpers that `tests/markdown_document.rs` and the crate's tests taken from it,
//! `src/markdown/tests/markdown_document.rs`, share, which each includes, so that each is written
//! once.

#![allow(dead_code)]

use base_markdown::{Document, ParseOptions};

pub(crate) fn empty() -> Document<&'static str> {
    Document::parse("", &ParseOptions::default()).unwrap()
}
