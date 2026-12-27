// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The helpers that `tests/insert_from.rs` and the crate's tests taken from it,
//! `src/markdown/tests/insert_from.rs` and `src/tests/insert_from.rs`, share, which each includes,
//! so that each is written once.

#![allow(dead_code)]

use crate::support;
use crate::support::fixture::canonical;
use crate::support::fixture::to_markdown;
use crate::support::session::Read;
use crate::support::unchanged_by_normalize;
use base_markdown::{stream::StreamError, CompileOptions, Document, ParseOptions};

pub(crate) fn parse(source: &str) -> Document {
    Document::parse(source.to_owned(), &ParseOptions::gfm()).unwrap()
}

/// The HTML that `document`'s tree, or a session's, renders as under GFM's options.
pub(crate) fn html(document: &impl Read) -> String {
    document.html_with(&CompileOptions::gfm())
}

// The error `result` is, as written.
pub(crate) fn failed<T>(result: Result<T, StreamError>) -> String {
    match result {
        Ok(_) => String::from("Ok"),
        Err(error) => format!("{:?}", error),
    }
}

// Check the invariants an edit keeps: normalizing reads back as it is written and is
// idempotent. `document` is what the commit of a session whose edit succeeded gives back,
// normalized once, so normalizing it again changes nothing.
pub(crate) fn check(document: &Document, context: &str) {
    assert!(unchanged_by_normalize(document), "{}", context);
    let normalized = support::normalized(document.clone());
    assert!(unchanged_by_normalize(&normalized), "{}", context);
    // A shortcut or collapsed reference whose text an edit changed has no spelling that binds as
    // its label, and is refused (#211).
    let written = match to_markdown(&normalized) {
        Ok(written) => written,
        Err(error) => {
            assert!(
                support::round_trip::refuses_reference_text(&normalized, &error)
                    || support::round_trip::refuses_ancestor_rule(&normalized, &error),
                "{}: {}",
                context,
                error
            );
            return;
        }
    };
    let again = support::normalized(normalized.clone());
    assert_eq!(to_markdown(&again).unwrap(), written, "{}", context);
    let read = parse(&written);
    assert_eq!(
        canonical(&read),
        canonical(&normalized),
        "{}: {:?}",
        context,
        written
    );
    assert_eq!(
        words(&html(&read)),
        words(&html(&normalized)),
        "{}: {:?}",
        context,
        written
    );
}

// `html` with each run of whitespace one space, and none next to a tag. The renderer writes a
// separator at the root's edge as a line ending, which reads back as none, and the line endings
// around a tight item's blocks as they were met, which the text does not depend on, but two
// words apart stay apart.
pub(crate) fn words(html: &str) -> String {
    html.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace("> ", ">")
        .replace(" <", "<")
}
