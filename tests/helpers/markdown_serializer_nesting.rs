// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The helpers that `tests/markdown_serializer_nesting.rs` and the crate's tests taken from it,
//! `src/markdown/tests/markdown_serializer_nesting.rs`, share, which each includes, so that each is
//! written once.

#![allow(dead_code)]

use base_markdown::message::Message;

pub(crate) const LIMIT: usize = 128;

pub(crate) fn assert_too_deep(result: Result<String, Message>, label: &str) {
    let error = result.expect_err(label);
    assert_eq!(error.rule_id, "nesting-too-deep", "{label}");
    assert_eq!(
        error.reason,
        "Content nested more than 128 levels deep cannot be serialized"
    );
}
