// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The helpers that `tests/markdown_serializer_line_ending.rs` and the crate's tests taken from it,
//! `src/markdown/tests/markdown_serializer_line_ending.rs`, share, which each includes, so that
//! each is written once.

#![allow(dead_code)]

use crate::support;
use crate::support::fixture::canonical;
use crate::support::unchanged_by_normalize;
use base_markdown::{markdown::to_markdown, Document, ParseOptions};
use pretty_assertions::assert_eq;

/// Serialize the normalized `document`, and check that the output is `expected`, that it parses
/// and normalizes back to the same tree, and that serializing that gives the same output.
pub(crate) fn assert_round_trip(document: Document<String>, expected: &str, label: &str) {
    let document = support::normalized(document);
    let output = to_markdown(&document).unwrap();
    assert_eq!(output, expected, "{label}");
    let reparsed =
        support::normalized(Document::parse(output.clone(), &ParseOptions::default()).unwrap());
    assert!(unchanged_by_normalize(&reparsed), "{}", label);
    assert_eq!(canonical(&reparsed), canonical(&document), "{label}");
    assert_eq!(to_markdown(&reparsed).unwrap(), output, "{label}");
}

pub(crate) fn assert_source(source: &str, expected: &str) {
    let document = Document::parse(source.to_string(), &ParseOptions::default()).unwrap();
    assert_round_trip(document, expected, source);
}
