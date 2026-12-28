// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The helpers that `tests/markdown_serializer_link_reference.rs` and the crate's tests taken from
//! it, `src/markdown/tests/markdown_serializer_link_reference.rs`, share, which each includes, so
//! that each is written once.

#![allow(dead_code)]

use crate::support;
use crate::support::fixture::canonical;
use crate::support::fixture::to_markdown;
use base_markdown::{Document, ParseOptions};
use pretty_assertions::assert_eq;

/// Serializes `document`, normalized, as `expected`, which reads back as the same tree and serializes the same.
pub(crate) fn assert_round_trip(
    document: Document<String>,
    options: &ParseOptions,
    expected: &str,
) {
    let document = support::normalized(document);
    let markdown = to_markdown(&document).unwrap();
    assert_eq!(markdown, expected);
    let reparsed = support::normalized(Document::parse(markdown.clone(), options).unwrap());
    assert_eq!(canonical(&reparsed), canonical(&document), "{markdown:?}");
    assert_eq!(to_markdown(&reparsed).unwrap(), markdown, "{markdown:?}");
}

/// The default options, but with references read by their definitions, as the fixtures are
/// (`ParseOptions::unbound_references`).
pub(crate) fn by_definitions() -> ParseOptions {
    ParseOptions {
        unbound_references: false,
        ..ParseOptions::default()
    }
}
